use super::*;
use crate::{
    actor::{Actor, ActorAppExt, ActorContext, ClassFields, FieldList},
    level::{collect_level, spawn_object, HiddenInGame, LevelObjectData, ObjectKind},
    prefab::Prefab,
    render::{LightHidden, LightMobility, NosPointLight},
    testing::{run, stop, test_app},
};

/// What the classes here were told.
#[derive(Resource, Default)]
struct Heard(Vec<String>);

/// Tells what its fields say as it begins.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
struct Switch {
    one: EventCall,
    tell: Vec<EventCall>,
}

impl Actor for Switch {
    const TICKS: bool = false;
    fn on_begin(&mut self, ctx: &mut ActorContext) {
        for call in std::iter::once(&self.one).chain(&self.tell) {
            if let Some(object) = call.object.get() {
                ctx.events().send(object, &call.event);
            }
        }
    }
}

/// Writes down what it's told; says which events it answers.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
struct Listener {}

impl Actor for Listener {
    const TICKS: bool = false;
    fn answers(e: &mut EventList) {
        e.add("open", "Opens it").add("close", "").add("open", "a second open: left out");
        // Its own `hide`, in place of the engine's: listed once, with its words.
        e.add("hide", "Hides it its own way");
    }
    fn on_event(&mut self, ctx: &mut ActorContext, name: &str, _from: Entity) {
        let me = ctx.ecs.get::<Name>(ctx.entity).map_or(String::new(), |n| n.as_str().to_owned());
        ctx.ecs.resource_mut::<Heard>().0.push(format!("{me} {name}"));
    }
}

fn app() -> App {
    let mut app = test_app(60.0);
    app.init_resource::<Heard>().add_actor::<Switch>().add_actor::<Listener>();
    app
}

fn lamp(name: &str) -> LevelObjectData {
    let point = ObjectKind::PointLight {
        color: [1.0; 3],
        intensity: 1.0,
        range: 5.0,
        mode: LightMobility::Dynamic,
        length: 0.0,
        shadows: false,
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
        groups: Default::default(),
    };
    LevelObjectData::new(name, Transform::IDENTITY, point)
}

fn listener(name: &str) -> LevelObjectData {
    LevelObjectData::new(name, Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("Listener"))
}

fn switch(fields: &[(&str, &str)]) -> LevelObjectData {
    let mut actor = ActorData::new("Switch");
    for (field, value) in fields {
        actor.set(field, value).unwrap();
    }
    LevelObjectData::new("Switch", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor)
}

fn names(events: Vec<EventInfo>) -> Vec<String> {
    events.into_iter().map(|e| e.name).collect()
}

#[test]
fn event_call_fields_are_known_saved_by_name_and_given_their_objects() {
    let mut app = app();
    let registry = app.world().resource::<ActorRegistry>();
    let class = &registry.0["Switch"];
    assert_eq!(class.calls.iter().map(String::as_str).collect::<Vec<_>>(), ["one", "tell"]);
    assert_eq!(class.arrays.get("tell"), Some(&FieldKind::EventCall), "known while empty");
    assert!(class.objects.is_empty(), "not object fields");
    assert_eq!(class.default_of("one"), Some(&EventCall::saved("", "")), "none, as a level saves it");
    assert!(class.fits("one", &EventCall::saved("Lamp", "turn_off")));
    assert!(!class.fits("one", &Value::String("Lamp".into())), "a name alone isn't one");

    // Several objects, each with its own event: a class's, a light's, any object's.
    let fields = [
        ("one", r#"{"object": "Door", "event": "open"}"#),
        (
            "tell",
            r#"[{"object": "Lamp", "event": "turn_off"}, {"object": "Box", "event": "hide"}, {"object": "Gone", "event": "open"},
                {"object": "Door", "event": "close"}]"#,
        ),
    ];
    let level = [switch(&fields), listener("Door"), lamp("Lamp"), LevelObjectData::new("Box", Transform::IDENTITY, ObjectKind::Empty)];
    let mut actor = level[0].actor.clone().unwrap();
    let mut renamed: Vec<String> = actor.object_names_mut(class).map(|n| n.clone()).collect();
    renamed.sort();
    assert_eq!(renamed, ["Box", "Door", "Door", "Gone", "Lamp"], "what a rename follows: the objects, not the events");
    let spawned: Vec<Entity> = level.iter().map(|o| spawn_object(app.world_mut(), o)).collect();
    run(&mut app, 0.1);
    let heard = &app.world().resource::<Heard>().0;
    assert_eq!(heard, &["Door open", "Door close"], "told in order; a name the level hasn't is none");
    assert!(app.world().get::<LightHidden>(spawned[2]).is_some(), "the lamp turned off");
    assert!(app.world().get::<HiddenInGame>(spawned[3]).is_some(), "the box hidden");

    // Stop puts back what they did; the level keeps the names.
    stop(&mut app);
    assert!(app.world().get::<LightHidden>(spawned[2]).is_none());
    assert!(app.world().get::<HiddenInGame>(spawned[3]).is_none());
    let saved = collect_level(app.world_mut(), "").objects;
    assert_eq!(saved.iter().find(|o| o.name == "Switch").and_then(|o| o.actor.as_ref()), level[0].actor.as_ref());
}

#[test]
fn an_object_answers_its_class_events_then_the_engines() {
    let mut app = app();
    let door = spawn_object(app.world_mut(), &listener("Door"));
    let light = spawn_object(app.world_mut(), &lamp("Lamp"));
    let sound = ObjectKind::Sound(crate::sound::SoundSource { sound: "a.wav".into(), ..default() });
    let sound = spawn_object(app.world_mut(), &LevelObjectData::new("Hum", Transform::IDENTITY, sound));
    let empty = spawn_object(app.world_mut(), &LevelObjectData::new("Box", Transform::IDENTITY, ObjectKind::Empty));
    let world = app.world();
    let door_events = answered_by(world, door);
    assert_eq!(names(door_events.clone()), ["open", "close", "hide", "show"], "its own first, a second open left out");
    assert_eq!(door_events[0].tooltip, "Opens it");
    assert_eq!(door_events[2].tooltip, "Hides it its own way", "its own words for one of the engine's");
    assert_eq!(names(answered_by(world, light)), ["turn_on", "turn_off", "toggle", "show", "hide"]);
    assert_eq!(names(answered_by(world, sound)), ["play", "stop", "show", "hide"]);
    assert_eq!(names(answered_by(world, empty)), ["show", "hide"]);
    assert!(answered_by(world, Entity::from_raw(9999)).is_empty(), "gone");
    let mut ctx = ActorContext { ecs: app.world_mut(), entity: door };
    assert_eq!(ctx.events().answered_by(light), ["turn_on", "turn_off", "toggle", "show", "hide"], "for game code too");
}

#[test]
fn lights_turn_on_off_and_toggle_on_events() {
    let mut app = app();
    let light = spawn_object(app.world_mut(), &lamp("Lamp"));
    let door = spawn_object(app.world_mut(), &listener("Door"));
    run(&mut app, 0.05);
    let send = |app: &mut App, to: Entity, event: &str| {
        crate::actor::send_event(app.world_mut(), to, event);
        run(app, 0.05);
    };
    let off = |app: &App| app.world().get::<LightHidden>(light).is_some();
    send(&mut app, light, "toggle");
    assert!(off(&app));
    send(&mut app, light, "toggle");
    assert!(!off(&app));
    send(&mut app, light, "turn_off");
    send(&mut app, light, "turn_off");
    assert!(off(&app), "off stays off");
    send(&mut app, light, "turn_on");
    assert!(!off(&app));
    // Not a light: nothing, but its class is told.
    send(&mut app, door, "turn_off");
    assert!(app.world().get::<NosPointLight>(door).is_none() && app.world().get::<LightHidden>(door).is_none());
    assert_eq!(app.world().resource::<Heard>().0, ["Door turn_off"]);
    // Its class answers `hide` itself: its meaning replaces the engine's, which
    // does nothing; `show` it doesn't list, so the engine does it.
    send(&mut app, door, "hide");
    assert!(app.world().get::<HiddenInGame>(door).is_none(), "its own hide, not the engine's");
    let shown = |app: &App| app.world().get::<HiddenInGame>(door).is_none();
    crate::actor::senses::show(app.world_mut(), door, false, true);
    assert!(!shown(&app));
    send(&mut app, door, "show");
    assert!(shown(&app), "shown by the engine");
    assert_eq!(app.world().resource::<Heard>().0, ["Door turn_off", "Door hide", "Door show"], "told every one");
    assert!(engine_answers(app.world(), door, "show") && !engine_answers(app.world(), door, "hide"));
    assert!(engine_answers(app.world(), light, "hide"), "no class");
}

#[test]
fn a_prefabs_event_calls_name_its_own_objects() {
    let mut app = app();
    let folder = std::env::temp_dir().join(format!("nos_prefab_calls_{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("Switched.prefab.ron");
    let fields = [("tell", r#"[{"object": "Door", "event": "open"}, {"object": "Outside", "event": "close"}]"#)];
    Prefab::new(vec![switch(&fields), listener("Door")]).save(&file).unwrap();
    let outside = spawn_object(app.world_mut(), &listener("Outside"));
    let mut copies = Vec::new();
    for x in [0.0, 5.0] {
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: outside };
        copies.push(ctx.world().spawn_prefab(file.to_str().unwrap(), Transform::from_xyz(x, 0.0, 0.0)));
    }
    run(&mut app, 0.1);
    for made in &copies {
        let switch = app.world().get::<Switch>(made[0]).expect("begun");
        assert_eq!(switch.tell[0].object.get(), Some(made[1]), "its own copy's door");
        assert_eq!(switch.tell[1].object.get(), Some(outside), "a name not in the prefab is the level's");
    }
    let heard = &app.world().resource::<Heard>().0;
    assert_eq!(heard.iter().filter(|h| *h == "Door open").count(), 2);
    let _ = std::fs::remove_dir_all(folder);
}

/// A kind of data with an event call: left out, as an object field is.
#[derive(Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
struct Note {
    words: String,
    tell: Vec<EventCall>,
}

#[test]
fn a_kind_of_data_has_no_event_calls() {
    let mut list = FieldList::of_rust::<Note>("Note", |_| {});
    assert!(list.calls.contains("tell"));
    crate::actor::data::leave_out_objects("Note", &mut list);
    assert!(list.calls.is_empty() && !list.has("tell") && !list.arrays.contains_key("tell"));
    assert!(list.has("words"));
}

#[test]
fn an_event_lists_name_slots_are_its_objects() {
    let mut one = EventCall::saved("Lamp", "turn_off");
    let names: Vec<_> = crate::actor::object_ref::name_slots(&mut one, true).into_iter().map(|v| v.clone()).collect();
    assert_eq!(names, [Value::String("Lamp".into())]);
    let mut list = Value::Seq(vec![EventCall::saved("A", "x"), Value::Bool(true), EventCall::saved("", "y")]);
    assert_eq!(crate::actor::object_ref::name_slots(&mut list, true).len(), 2, "not what isn't a call");
    assert_eq!(EventCall::read(&EventCall::saved("Lamp", "turn_off")), Some(("Lamp".into(), "turn_off".into())));
    assert_eq!(EventCall::read(&Value::Bool(true)), None);
}
