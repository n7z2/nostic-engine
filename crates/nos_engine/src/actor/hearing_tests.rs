use serde::{Deserialize, Serialize};

use super::*;
use crate::{
    actor::{Actor, ActorAppExt, ActorContext, ActorData, ClassFields},
    level::{spawn_object, LevelObjectData, ObjectKind, Shape},
    character::Character,
    testing::{floor, run, solid, stop, test_app_with},
};

/// Listens as far as `range`, `through_walls` of it through walls, and writes
/// down what it hears; with `deafen`, stops listening at its first noise.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
struct Ears {
    range: f32,
    through_walls: f32,
    deafen: bool,
    #[serde(skip)]
    heard: Vec<Noise>,
}

impl Actor for Ears {
    const TICKS: bool = false;
    fn on_begin(&mut self, ctx: &mut ActorContext) {
        let me = ctx.me();
        assert!(ctx.hearing().set_range(me, self.range));
        assert!(ctx.hearing().set_through_walls(me, self.through_walls));
    }
    fn on_noise_heard(&mut self, ctx: &mut ActorContext, noise: &Noise) {
        self.heard.push(noise.clone());
        if self.deafen {
            let me = ctx.me();
            ctx.hearing().set_range(me, 0.0);
        }
    }
}

/// A character standing still, to be in the way.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[require(Character)]
struct Body;

impl Actor for Body {
    const TICKS: bool = false;
}

/// [`Ears`] as a component's class: listens from a component of its object, 10 m,
/// nothing through walls.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
struct EarsPart {
    #[serde(skip)]
    heard: Vec<Noise>,
}

impl Actor for EarsPart {
    const TICKS: bool = false;
    const COMPONENT: bool = true;
    fn on_begin(&mut self, ctx: &mut ActorContext) {
        let me = ctx.me();
        assert!(ctx.hearing().set_range(me, 10.0) && ctx.hearing().set_through_walls(me, 0.0));
    }
    fn on_noise_heard(&mut self, _: &mut ActorContext, noise: &Noise) {
        self.heard.push(noise.clone());
    }
}

fn app() -> App {
    test_app_with(60.0, |app: &mut App| {
        app.add_actor::<Ears>().add_actor::<Body>().add_actor::<EarsPart>();
    })
}

fn ears(app: &mut App, at: Vec3, range: f32, through_walls: f32) -> Entity {
    let mut data = ActorData::new("Ears");
    data.set("range", &format!("{range:?}")).unwrap();
    data.set("through_walls", &format!("{through_walls:?}")).unwrap();
    let object = LevelObjectData::new("Ears", Transform::from_translation(at), ObjectKind::Empty).with_actor(data);
    spawn_object(app.world_mut(), &object)
}

fn thing(app: &mut App, at: Vec3) -> Entity {
    spawn_object(app.world_mut(), &LevelObjectData::new("Thing", Transform::from_translation(at), ObjectKind::Empty))
}

fn ctx(app: &mut App, entity: Entity) -> ActorContext<'_> {
    ActorContext { ecs: app.world_mut(), entity }
}

/// The tags of what `of` heard.
fn heard(app: &App, of: Entity) -> Vec<String> {
    app.world().get::<Ears>(of).unwrap().heard.iter().map(|n| n.tag.clone()).collect()
}

#[test]
fn heard_within_its_range_times_the_loudness_and_the_noises_own_range() {
    let mut app = app();
    let listener = ears(&mut app, Vec3::ZERO, 10.0, 1.0);
    let maker = thing(&mut app, Vec3::new(6.0, 0.0, 0.0));
    run(&mut app, 0.1);
    assert_eq!(ctx(&mut app, maker).hearing().range(listener), 10.0);
    assert_eq!(ctx(&mut app, maker).hearing().range(maker), 0.0, "it doesn't listen");
    assert_eq!(ctx(&mut app, maker).hearing().through_walls(maker), 1.0);

    let x = |x: f32| Vec3::new(x, 0.0, 0.0);
    ctx(&mut app, maker).hearing().emit(x(6.0), 1.0, 0.0, "near");
    ctx(&mut app, maker).hearing().emit(x(12.0), 1.0, 0.0, "beyond");
    ctx(&mut app, maker).hearing().emit(x(12.0), 1.5, 0.0, "loud");
    ctx(&mut app, maker).hearing().emit(x(4.0), 0.5, 0.0, "quiet");
    ctx(&mut app, maker).hearing().emit(x(6.0), 0.5, 0.0, "too quiet");
    ctx(&mut app, maker).hearing().emit(x(6.0), 1.0, 5.0, "short");
    ctx(&mut app, maker).hearing().emit(x(6.0), 1.0, 7.0, "long enough");
    ctx(&mut app, maker).hearing().emit(x(1.0), 0.0, 0.0, "silent");
    ctx(&mut app, maker).hearing().emit(Vec3::NAN, 1.0, 0.0, "nowhere");
    assert!(heard(&app, listener).is_empty(), "told after the frame's movement");
    app.update();
    assert_eq!(heard(&app, listener), ["near", "loud", "quiet", "long enough"], "in the order they were made");
    let noise = app.world().get::<Ears>(listener).unwrap().heard[0].clone();
    assert_eq!(noise, Noise { at: x(6.0), loudness: 1.0, maker, tag: "near".into() });

    // Made for another object: that one is the maker, and doesn't hear it.
    ctx(&mut app, maker).hearing().emit_by(listener, x(1.0), 1.0, 0.0, "its own");
    ctx(&mut app, listener).hearing().emit(x(1.0), 1.0, 0.0, "made itself");
    ctx(&mut app, listener).hearing().emit_by(maker, x(2.0), 1.0, 0.0, " told ");
    app.update();
    let all = &app.world().get::<Ears>(listener).unwrap().heard;
    assert_eq!(all.len(), 5);
    assert_eq!((all[4].maker, all[4].tag.as_str()), (maker, "told"), "trimmed");
}

#[test]
fn walls_leave_their_share_of_the_range_and_bodies_none() {
    let mut app = app();
    spawn_object(app.world_mut(), &floor());
    let listener = ears(&mut app, Vec3::new(0.0, 1.0, 0.0), 10.0, 0.5);
    // A wall across +X, 2 m away.
    spawn_object(app.world_mut(), &solid(Shape::Cuboid { size: [0.2, 3.0, 20.0] }, Transform::from_xyz(2.0, 1.5, 0.0)));
    // A character across -X.
    let body = LevelObjectData::new("Body", Transform::from_xyz(-2.0, 0.0, 0.0), ObjectKind::Empty).with_actor(ActorData::new("Body"));
    spawn_object(app.world_mut(), &body);
    let maker = thing(&mut app, Vec3::new(0.0, 1.0, 8.0));
    run(&mut app, 0.2);
    let at = |x: f32| Vec3::new(x, 1.0, 0.0);
    let mut hearing = |at: Vec3, tag: &str| ctx(&mut app, maker).hearing().emit(at, 1.0, 0.0, tag);
    hearing(at(4.0), "behind the wall, within half");
    hearing(at(6.0), "behind the wall, beyond half");
    hearing(at(-6.0), "behind a body");
    hearing(Vec3::new(0.0, 1.0, 8.0), "in the open");
    app.update();
    assert_eq!(heard(&app, listener), ["behind the wall, within half", "behind a body", "in the open"]);

    assert!(ctx(&mut app, maker).hearing().set_through_walls(listener, 0.0));
    assert_eq!(ctx(&mut app, maker).hearing().through_walls(listener), 0.0);
    ctx(&mut app, maker).hearing().emit(at(2.5), 1.0, 0.0, "just behind it");
    ctx(&mut app, maker).hearing().emit(at(1.5), 1.0, 0.0, "this side of it");
    app.update();
    assert_eq!(heard(&app, listener).len(), 4, "none through walls");
    assert_eq!(heard(&app, listener)[3], "this side of it");
    assert!(ctx(&mut app, maker).hearing().set_through_walls(listener, 7.0));
    assert_eq!(ctx(&mut app, maker).hearing().through_walls(listener), 1.0, "kept from 0 to 1");
}

#[test]
fn noises_wait_while_paused_and_hearing_ends_with_play() {
    let mut app = app();
    let listener = ears(&mut app, Vec3::ZERO, 5.0, 1.0);
    let maker = thing(&mut app, Vec3::X);
    run(&mut app, 0.1);
    ctx(&mut app, maker).world().set_paused(true);
    ctx(&mut app, maker).hearing().emit(Vec3::X, 1.0, 0.0, "in the pause");
    run(&mut app, 0.1);
    assert!(heard(&app, listener).is_empty(), "waits");
    ctx(&mut app, maker).world().set_paused(false);
    app.update();
    assert_eq!(heard(&app, listener), ["in the pause"]);

    // Stopped listening in its own on_noise_heard: the next noise of the frame isn't heard.
    app.world_mut().get_mut::<Ears>(listener).unwrap().deafen = true;
    ctx(&mut app, maker).hearing().emit(Vec3::X, 1.0, 0.0, "first");
    ctx(&mut app, maker).hearing().emit(Vec3::X, 1.0, 0.0, "second");
    app.update();
    assert_eq!(heard(&app, listener), ["in the pause", "first"]);
    assert!(app.world().get::<Hearing>(listener).is_some());

    ctx(&mut app, maker).hearing().emit(Vec3::X, 1.0, 0.0, "as play stops");
    assert!(ctx(&mut app, maker).hearing().set_range(listener, 5.0));
    stop(&mut app);
    assert!(app.world().get::<Hearing>(listener).is_none(), "set from code until play stops");
    assert!(app.world().resource::<Noises>().0.is_empty(), "nor kept for the next play");
    assert!(!ctx(&mut app, maker).hearing().set_range(Entity::from_raw(9999), 1.0), "gone");
}

#[test]
fn a_listener_hears_within_reach_or_with_a_clear_line() {
    let hearing = Hearing { range: 10.0, through_walls: 0.25 };
    let noise = |x: f32, loudness: f32| Noise { at: Vec3::new(x, 0.0, 0.0), loudness, maker: Entity::PLACEHOLDER, tag: String::new() };
    let asked = std::cell::Cell::new(0);
    let clear = |answer: bool| {
        asked.set(asked.get() + 1);
        answer
    };
    assert!(hearing.hears(Vec3::ZERO, &noise(2.0, 1.0), 0.0, || clear(false)), "within a quarter: walls or not");
    assert_eq!(asked.get(), 0, "the line isn't asked for");
    assert!(hearing.hears(Vec3::ZERO, &noise(8.0, 1.0), 0.0, || clear(true)));
    assert!(!hearing.hears(Vec3::ZERO, &noise(8.0, 1.0), 0.0, || clear(false)));
    assert!(!hearing.hears(Vec3::ZERO, &noise(11.0, 1.0), 0.0, || clear(true)), "beyond its range");
    assert!(hearing.hears(Vec3::ZERO, &noise(19.0, 2.0), 0.0, || clear(true)));
    assert!(!hearing.hears(Vec3::ZERO, &noise(8.0, 1.0), 6.0, || clear(true)), "beyond the noise's own");
    assert!(!Hearing::default().hears(Vec3::ZERO, &noise(0.0, 1.0), 0.0, || true), "deaf by default");
}

/// A solid 1 m box at `at` with one component in its middle, of `class` if any.
fn box_with_component(app: &mut App, name: &str, at: Vec3, class: Option<&str>) -> (Entity, Entity) {
    let mut object = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_translation(at));
    object.name = name.into();
    let mut part = crate::level::ObjectComponentData::new("Collision Volume", "Part").unwrap();
    part.actor = class.map(ActorData::new);
    object.components = vec![part];
    let object = spawn_object(app.world_mut(), &object);
    let part = crate::level::components::component_entities(app.world(), object)[0];
    (object, part)
}

/// A component listening hears as its object: from inside its object's solid model, which
/// doesn't stop what it hears, and not its object's noises (nor its own); a component's
/// noise made inside its object's model isn't stopped by it either.
#[test]
fn a_component_hears_as_its_object_and_makes_noise_as_it() {
    let mut app = app();
    let (speaker, ears) = box_with_component(&mut app, "Speaker", Vec3::new(0.0, 1.0, 0.0), Some("EarsPart"));
    let (radio, tuner) = box_with_component(&mut app, "Radio", Vec3::new(5.0, 1.0, 0.0), None);
    run(&mut app, 0.2);
    assert_eq!(ctx(&mut app, radio).hearing().range(ears), 10.0);
    let at = |x: f32| Vec3::new(x, 1.0, 0.0);
    ctx(&mut app, radio).hearing().emit(at(3.0), 1.0, 0.0, "in the open");
    ctx(&mut app, radio).hearing().emit_by(tuner, at(5.0), 1.0, 0.0, "in the radio");
    ctx(&mut app, radio).hearing().emit_by(speaker, at(0.0), 1.0, 0.0, "its object's");
    ctx(&mut app, radio).hearing().emit_by(ears, at(0.0), 1.0, 0.0, "its own");
    app.update();
    let heard: Vec<_> = app.world().get::<EarsPart>(ears).unwrap().heard.iter().map(|n| (n.tag.clone(), n.maker)).collect();
    assert_eq!(heard, [("in the open".to_owned(), radio), ("in the radio".to_owned(), tuner)], "told who made it, as given");
}
