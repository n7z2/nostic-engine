//! Keep Changes while playing (K; Unreal: Keep Simulation Changes): the selected
//! objects stay as they are now when play stops, which puts everything else back.
//! Nothing of the level changes before that: what's kept waits beside each object
//! ([`Kept`]), and Stop puts it into the level as one undo step, not saved yet.
//!
//! What's kept is what Properties shows of an object: its place, where physics or the
//! game moved it too, and its settings, whoever changed them. Not what only runs
//! (speeds, timers, its class's own values as they change). A locked object's place
//! stays, as it can't be moved; names stay, as other objects go by them. What the game
//! made while playing isn't in the level, so it can't be kept; what it destroyed after
//! it was kept comes back as kept. Kept twice, the last time counts.
//!
//! What's in the middle of an edit as play stops (a colour being picked, a number held
//! or typed, an asset on its way into the level) was meant for what played, so it ends
//! there, with nothing put into the level or back ([`end_half_done_edits`]).

use bevy::{prelude::*, state::state::OnExit};
use bevy_egui::{egui, EguiContext};
use nos_engine::{
    actor::{before_play, object_as_placed, StopSet},
    level::{apply_object, TransformData},
    prelude::*,
};

use crate::{
    colour_picker::{self, PickedNow},
    details::{is_playing, put_level_settings_back},
    history::{change_as_one_step, rebuild_object},
    live_move,
    menu::MenuCommand,
    property_menu,
    shortcuts::{self, Command},
    theme::{self, icons},
    toast::ToastKind,
    ui::EditorState,
};

/// How an object is to be once play stops.
#[derive(Component, Clone, Debug)]
pub struct Kept(LevelObjectData);

pub fn build(app: &mut App) {
    app.add_systems(OnExit(EngineMode::Playing), end_half_done_edits.before(put_kept_in));
    // Once the level is as it was before play, its settings too.
    app.add_systems(OnExit(EngineMode::Playing), put_kept_in.after(StopSet::Restore).after(put_level_settings_back));
}

/// Keeps `objects` as they are now, and says which. Nothing if it isn't playing.
pub fn keep(world: &mut World, objects: &[Entity]) {
    if !is_playing(world) || objects.is_empty() {
        return;
    }
    let (mut kept, mut same, mut made, mut parts) = (vec![], vec![], vec![], vec![]);
    for &object in objects {
        let name = world.get::<Name>(object).map_or_else(|| "An object".to_owned(), |n| n.to_string());
        let Some(before) = before_play(world, object) else {
            if world.get::<LevelObject>(object).is_some() { made.push(name) } else { parts.push(name) };
            continue;
        };
        let Some(now) = object_as_placed(world, object).map(|now| to_keep(before, now)) else { continue };
        if now == *before {
            // Also if it was kept otherwise before: the last time counts.
            world.entity_mut(object).remove::<Kept>();
            same.push(name);
        } else {
            world.entity_mut(object).insert(Kept(now));
            kept.push(name);
        }
    }
    let (kind, text, more) = told(&kept, &same, &made, &parts);
    world.resource_mut::<EditorState>().toasts.push(kind, text, more);
}

/// `now` as it's kept of an object that was `before` as play started.
fn to_keep(before: &LevelObjectData, mut now: LevelObjectData) -> LevelObjectData {
    now.name.clone_from(&before.name);
    now.transform = if now.locked { before.transform } else { moved(&before.transform, &now.transform) };
    now
}

/// Where something is now, but as it was where it hardly moved: physics leaves
/// what it never moved a few millionths off.
fn moved(before: &TransformData, now: &TransformData) -> TransformData {
    let (was, is) = (Transform::from(before), Transform::from(now));
    TransformData {
        translation: if was.translation.abs_diff_eq(is.translation, 1e-4) { before.translation } else { now.translation },
        rotation: if was.rotation.angle_between(is.rotation) < 1e-3 { before.rotation } else { now.rotation },
        scale: if was.scale.abs_diff_eq(is.scale, 1e-4) { before.scale } else { now.scale },
    }
}

/// "Crate", or "3 objects".
fn named(names: &[String]) -> String {
    match names {
        [one] => one.clone(),
        many => format!("{} objects", many.len()),
    }
}

/// The toast: what's kept, and what isn't and why.
fn told(kept: &[String], same: &[String], made: &[String], parts: &[String]) -> (ToastKind, String, String) {
    let mut more = Vec::new();
    if !made.is_empty() {
        more.push(format!("Not kept: {}, made by the game while playing", named(made)));
    }
    if !parts.is_empty() {
        more.push(format!("Not kept: {}, not an object of the level by itself", named(parts)));
    }
    if !same.is_empty() {
        more.push(format!("Nothing to keep: {} {} as before Play", named(same), if same.len() == 1 { "is" } else { "are" }));
    }
    if !kept.is_empty() {
        let stays = if kept.len() == 1 { "It stays as it is now when you stop" } else { "They stay as they are now when you stop" };
        let sub = std::iter::once(stays.to_owned()).chain(more).collect::<Vec<_>>().join("\n");
        return (ToastKind::Success, format!("Kept {}", named(kept)), sub);
    }
    let kind = if made.is_empty() && parts.is_empty() { ToastKind::Info } else { ToastKind::Fail };
    (kind, more.remove(0), more.join("\n"))
}

/// Play stops: edits still going on were of what played, not of the level it goes
/// back to. The frame's panels, drawn after this, start with none.
fn end_half_done_edits(world: &mut World) {
    live_move::let_go(world);
    for ctx in &contexts(world) {
        colour_picker::store(ctx, None);
        property_menu::forget_chosen(ctx);
        let_go(ctx);
    }
    // Else the history would see the colour as it was before the pick.
    world.insert_resource(PickedNow::default());
    let Some(mut state) = world.get_resource_mut::<EditorState>() else { return };
    state.colour_picker = default();
    (state.object_pick, state.eyedropper_on) = (None, false);
    (state.placing, state.dragged_in, state.drop_to_floor) = (None, None, false);
}

fn contexts(world: &mut World) -> Vec<egui::Context> {
    let mut contexts = world.query::<&mut EguiContext>();
    contexts.iter_mut(world).map(|mut context| context.get_mut().clone()).collect()
}

/// [`let_go`] of every panel.
pub fn let_go_of_panels(world: &mut World) {
    contexts(world).iter().for_each(let_go);
}

/// Ends what the mouse's left button holds in the panels, if it's down; what's being
/// typed stays. Gives whether it was.
pub fn release_mouse(world: &mut World) -> bool {
    let contexts = contexts(world);
    let down = contexts.iter().any(|ctx| ctx.input(|i| i.pointer.primary_down()));
    if down {
        contexts.iter().for_each(let_go_of_mouse);
    }
    down
}

/// Ends what the mouse holds and what's being typed in `ctx`, without what was typed
/// counting: the button is up as far as the panels know, until it's pressed again.
fn let_go(ctx: &egui::Context) {
    let_go_of_mouse(ctx);
    if let Some(box_) = ctx.memory(|m| m.focused()) {
        // Where egui's number boxes, and ours, keep the text until it counts.
        ctx.data_mut(|d| d.remove::<String>(box_));
        ctx.memory_mut(|m| m.surrender_focus(box_));
    }
}

fn let_go_of_mouse(ctx: &egui::Context) {
    ctx.stop_dragging();
    ctx.input_mut(|input| input.pointer = default());
    egui::DragAndDrop::clear_payload(ctx);
}

/// Play stopped and the level is as it was: what was kept goes into it.
fn put_kept_in(world: &mut World) {
    let mut query = world.query::<(Entity, &Kept)>();
    let kept: Vec<(Entity, LevelObjectData)> = query.iter(world).map(|(e, kept)| (e, kept.0.clone())).collect();
    if kept.is_empty() {
        return;
    }
    change_as_one_step(world, MenuCommand::KeepChanges.label(), |world| {
        for (object, data) in kept {
            world.entity_mut(object).remove::<Kept>();
            if !apply_object(world, object, &data) {
                let new = rebuild_object(world, object, &data);
                world.resource_mut::<EditorState>().selected.add([new]);
            }
        }
    });
}

/// The line at the top of Properties while playing: what becomes of what's changed
/// there, of the object shown.
pub fn note(ui: &mut egui::Ui, world: &World, object: Entity) {
    let keys = shortcuts::text(ui.ctx(), Command::Menu(MenuCommand::KeepChanges));
    let label = MenuCommand::KeepChanges.label();
    let how = if keys.is_empty() { format!("Edit > {label}") } else { format!("{label}, {keys}") };
    let (icon, text, colour) = if world.get::<Kept>(object).is_some() {
        (icons::BOOKMARK_SIMPLE, format!("Kept for Stop. Later changes go, unless kept again{}.", if keys.is_empty() { String::new() } else { format!(" ({keys})") }), theme::ACCENT)
    } else if before_play(world, object).is_some() {
        (icons::ARROW_U_UP_LEFT, format!("Playing: changes go on Stop, unless kept ({how})."), theme::TEXT_DIM)
    } else {
        (icons::ARROW_U_UP_LEFT, "Made by the game while playing: goes on Stop.".to_owned(), theme::TEXT_DIM)
    };
    ui.label(egui::RichText::new(format!("{icon}  {text}")).size(11.5).color(colour));
    ui.add_space(4.0);
}

#[cfg(test)]
pub(crate) mod tests {
    use bevy::{ecs::system::RunSystemOnce, window::PrimaryWindow};
    use bevy_egui::EguiUserTextures;
    use nos_engine::{
        actor::{Actor, ActorAppExt, ActorContext, ClassFields},
        bake::BakeCountdown,
        level::{collect_level, object_data, EnvironmentData, spawn_object, LevelPlugin},
        pause::is_held,
        physics::PhysicsProp,
        testing::{floor, key, player_camera, run, solid, stop, test_app_with},
    };

    use super::*;
    use crate::{
        camera::{self, EditorCamera},
        EditorHidden,
        details::set_object,
        history::{EditorHistory, HistoryPlugin},
        preferences::Preferences,
    };
    use bevy::input::ButtonState;

    /// A class that does everything a game does to objects: carries Cup, makes
    /// Ghost, dims Lamp, destroys what it's told and counts on its own field.
    #[derive(Component, Default, serde::Serialize, serde::Deserialize, ClassFields)]
    #[serde(default)]
    struct Busy {
        speed: f32,
    }

    impl Actor for Busy {
        fn on_begin(&mut self, ctx: &mut ActorContext) {
            self.speed += 100.0; // its own, not the level's
            let find = |ctx: &mut ActorContext, name: &str| ctx.world().find(name).unwrap();
            let (cup, tray, lamp) = (find(ctx, "Cup"), find(ctx, "Tray"), find(ctx, "Lamp"));
            ctx.transform().attach(cup, tray, Transform::from_xyz(0.0, 0.5, 0.0));
            ctx.light().set_intensity(lamp, 0.25);
            ctx.world().spawn(&LevelObjectData::new("Ghost", Transform::IDENTITY, ObjectKind::Empty));
        }

        fn on_tick(&mut self, ctx: &mut ActorContext, _dt: f32) {
            if let Some(Destroy(object)) = ctx.ecs.remove_resource::<Destroy>() {
                ctx.world().despawn(object);
            }
        }
    }

    /// What [`Busy`] is to destroy.
    #[derive(Resource)]
    pub struct Destroy(pub Entity);

    fn cube(name: &str, at: Vec3) -> LevelObjectData {
        let mut data = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_translation(at));
        data.name = name.into();
        data
    }

    /// The editor with a level opened, editing.
    pub fn editor() -> App {
        let mut app = test_app_with(60.0, |app: &mut App| {
            app.init_resource::<EditorState>()
                .init_resource::<EguiUserTextures>()
                .init_resource::<BakeCountdown>()
                .init_resource::<Preferences>()
                .init_resource::<ActiveSequence>();
            app.add_plugins((LevelPlugin, HistoryPlugin, camera::play_in_editor_keys, crate::play_pause::build, crate::detach::build, crate::details::build, crate::live_move::build, build));
            app.add_systems(Update, crate::menu::menu_shortcuts.run_if(crate::detach::view_is_the_editors));
            app.add_actor::<Busy>();
        });
        app.world_mut().spawn((Window::default(), PrimaryWindow, EguiContext::default()));
        app.world_mut().spawn((player_camera(), EditorCamera { yaw: 0.0, pitch: 0.0 }, EditorHidden));
        stop(&mut app);
        let lamp = ObjectKind::PointLight {
            color: [1.0; 3], intensity: 2.0, range: 5.0, mode: LightMobility::Dynamic, length: 0.0, shadows: false, fog_glow: 1.0,
            fades_evenly: false, fade_curve: 2.0, shine: 1.0, bounce: 1.0, bulb_size: 0.0, shadow_offset: 0.0,
            shadow_offset_on_slopes: 0.0, shadows_in_fog: false, warmth: 6500.0, colour_from_warmth: false, groups: default(),
        };
        let objects = [
            floor(),
            LevelObjectData::new("Player", Transform::from_xyz(0.0, 0.0, 8.0), ObjectKind::Player),
            LevelObjectData { physics: Some(PhysicsProp::default()), ..cube("Crate", Vec3::new(0.0, 4.0, 0.0)) },
            cube("Wall", Vec3::new(5.0, 0.5, 0.0)).with_static(),
            cube("Tray", Vec3::new(-5.0, 1.0, 0.0)),
            cube("Cup", Vec3::new(-8.0, 0.5, 0.0)),
            LevelObjectData::new("Lamp", Transform::from_xyz(0.0, 3.0, 0.0), lamp),
            LevelObjectData::new("Boss", Transform::IDENTITY, ObjectKind::Empty).with_actor(nos_engine::actor::ActorData::new("Busy")),
        ];
        for object in &objects {
            spawn_object(app.world_mut(), object);
        }
        // As opened from a file: nothing of it is a step.
        app.world_mut().resource_mut::<CurrentLevel>().generation += 1;
        run(&mut app, 0.2);
        app.world_mut().resource_mut::<EditorState>().toasts = default();
        app.world_mut().resource_mut::<BakeCountdown>().0 = None;
        app
    }

    pub fn play(app: &mut App) {
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
        run(app, 0.1);
    }

    pub fn find(app: &mut App, name: &str) -> Entity {
        let mut query = app.world_mut().query_filtered::<(Entity, &Name), With<LevelObject>>();
        query.iter(app.world()).find(|(_, n)| n.as_str() == name).unwrap_or_else(|| panic!("no {name}")).0
    }

    pub fn data(app: &mut App, name: &str) -> LevelObjectData {
        let object = find(app, name);
        object_data(app.world().entity(object)).unwrap()
    }

    pub fn x(app: &mut App, name: &str) -> f32 {
        data(app, name).transform.translation[0]
    }

    /// Changed in Properties.
    pub fn edit(app: &mut App, name: &str, change: impl FnOnce(&mut LevelObjectData)) {
        let object = find(app, name);
        let mut data = object_data(app.world().entity(object)).unwrap();
        change(&mut data);
        set_object(app.world_mut(), object, &data);
    }

    pub fn select(app: &mut App, names: &[&str]) {
        let objects: Vec<Entity> = names.iter().map(|name| find(app, name)).collect();
        app.world_mut().resource_mut::<EditorState>().selected.set(objects);
    }

    /// Keep Changes of these, and the toast it shows.
    pub fn keep_these(app: &mut App, names: &[&str]) -> (String, String) {
        select(app, names);
        crate::menu::run(app.world_mut(), MenuCommand::KeepChanges);
        let mut state = app.world_mut().resource_mut::<EditorState>();
        let toasts = std::mem::take(&mut state.toasts);
        toasts.list().last().map(|t| (t.text.clone(), t.sub_text.clone())).unwrap_or_default()
    }

    pub fn level(app: &mut App) -> Vec<LevelObjectData> {
        collect_level(app.world_mut(), "").objects
    }

    pub fn history(app: &App) -> (Option<String>, bool) {
        let history = app.world().resource::<EditorHistory>();
        (history.next_label(crate::history::HistoryRequest::Undo).map(str::to_owned), history.unsaved())
    }

    pub fn undo_or_redo(app: &mut App, command: MenuCommand) {
        crate::menu::run(app.world_mut(), command);
        app.update();
    }

    /// Several objects kept, the rest back as it was; one undo step, unsaved.
    #[test]
    fn whats_kept_is_in_the_level_after_stop_as_one_step() {
        let mut app = editor();
        let before = level(&mut app);
        assert_eq!(history(&app).1, false, "{:?}", history(&app));
        play(&mut app);
        run(&mut app, 2.0);
        edit(&mut app, "Wall", |o| o.transform.translation[0] = 7.0);
        edit(&mut app, "Tray", |o| o.tags = vec!["Kept".into()]);
        edit(&mut app, "Boss", |o| o.transform.translation[0] = 9.0);
        let (text, more) = keep_these(&mut app, &["Crate", "Wall", "Tray"]);
        assert_eq!((text.as_str(), more.as_str()), ("Kept 3 objects", "They stay as they are now when you stop"));
        let landed = data(&mut app, "Crate").transform;
        assert!(landed.translation[1] < 1.0, "fell: {landed:?}");
        // Later changes go.
        edit(&mut app, "Wall", |o| o.transform.translation[0] = 20.0);
        stop(&mut app);
        let crate_now = Transform::from(&data(&mut app, "Crate").transform);
        assert!(crate_now.translation.abs_diff_eq(landed.translation.into(), 1e-5), "{crate_now:?}");
        assert_eq!((x(&mut app, "Wall"), x(&mut app, "Boss")), (7.0, 0.0));
        assert_eq!(data(&mut app, "Tray").tags, ["Kept"]);
        app.update();
        let after = level(&mut app);
        assert_eq!(history(&app), (Some("Keep Changes".into()), true), "one step, not saved");
        assert_eq!(after.len(), before.len());
        undo_or_redo(&mut app, MenuCommand::Undo);
        assert_eq!(level(&mut app), before);
        assert_eq!(history(&app), (None, false), "as saved again");
        undo_or_redo(&mut app, MenuCommand::Redo);
        assert_eq!(level(&mut app), after);

        // The next Play starts from it, and leaves nothing more behind.
        play(&mut app);
        assert!((x(&mut app, "Wall") - 7.0).abs() < 1e-4);
        stop(&mut app);
        app.update();
        assert_eq!(level(&mut app), after);
        undo_or_redo(&mut app, MenuCommand::Undo);
        assert_eq!(level(&mut app), before, "no step of its own");
    }

    /// Everything the Create menu has, with every setting all objects have and one
    /// of its kind changed while playing: it's there at once, goes on Stop, and
    /// stays if it was kept.
    #[test]
    fn every_kind_of_object_changes_while_playing_and_goes_or_is_kept() {
        let mut app = editor();
        let mut objects = Vec::new();
        for (i, mut object) in crate::add::one_of_each().into_iter().enumerate() {
            object.name = format!("{} {i}", object.name);
            object.transform.translation = [i as f32 * 4.0, 2.0, -30.0];
            // What moves by itself is seen in the other tests.
            object.physics = None;
            objects.push(spawn_object(app.world_mut(), &object));
        }
        run(&mut app, 0.1);
        let of = |app: &App, id: Entity| object_data(app.world().entity(id)).unwrap();
        let before: Vec<_> = objects.iter().map(|id| of(&app, *id)).collect();
        play(&mut app);
        let mut changed = Vec::new();
        for (id, before) in objects.iter().zip(&before) {
            let mut data = before.clone();
            data.transform = (&Transform::from_xyz(before.transform.translation[0], 6.0, -20.0).with_scale(Vec3::splat(1.5))).into();
            data.tags.push("Changed".into());
            data.hide_beyond = Some(30.0);
            data.casts_shadow = Some(!before.casts_shadow.unwrap_or(before.kind.casts_shadow()));
            data.collision.filter = if before.collision.filter.is_empty() { "No Collision".into() } else { String::new() };
            data.collision.hit_events = !before.collision.hit_events;
            data.hidden_in_editor = true;
            match &mut data.kind {
                ObjectKind::Primitive { color, .. } => *color = [0.1, 0.2, 0.3, 1.0],
                ObjectKind::PointLight { intensity, .. } | ObjectKind::SpotLight { intensity, .. } => *intensity += 1.0,
                ObjectKind::DirectionalLight(sun) => sun.intensity += 1.0,
                ObjectKind::AmbientLight(ambient) => ambient.intensity += 1.0,
                ObjectKind::HeightFog(fog) => fog.end += 1.0,
                ObjectKind::Tv { video, .. } => *video = Some("Videos/other.mp4".into()),
                ObjectKind::Sound(sound) => sound.volume *= 0.5,
                _ => {}
            }
            set_object(app.world_mut(), *id, &data);
            assert_eq!(of(&app, *id), data, "at once");
            changed.push(data);
        }
        app.update();
        // Every second one is kept, as it is then: the Player has fallen a little
        // in that frame.
        let now: Vec<_> = objects.iter().map(|id| of(&app, *id)).collect();
        for (now, changed) in now.iter().zip(&changed) {
            if changed.kind != ObjectKind::Player {
                assert_eq!(now, changed);
            }
        }
        let kept: Vec<Entity> = objects.iter().copied().step_by(2).collect();
        keep(app.world_mut(), &kept);
        stop(&mut app);
        app.update();
        for (i, id) in objects.iter().enumerate() {
            let expected = if i % 2 == 0 { &now[i] } else { &before[i] };
            assert_eq!(of(&app, *id), *expected);
        }
        undo_or_redo(&mut app, MenuCommand::Undo);
        assert!(objects.iter().zip(&before).all(|(id, before)| of(&app, *id) == *before));
    }

    /// A Player given Level Settings > Game's player class as play started keeps no
    /// class of its own: it still follows Level Settings and the project after Stop.
    #[test]
    fn keeping_a_player_keeps_no_class_the_level_gave_it() {
        use nos_engine::actor::{game_classes::GameClasses, ActorData};
        let mut app = editor();
        app.world_mut().insert_resource(GameClasses { player_class: Some("Busy".into()), ..default() });
        play(&mut app);
        let player = find(&mut app, "Player");
        assert_eq!(app.world().get::<ActorData>(player).map(|a| a.class.as_str()), Some("Busy"), "given as play started");
        edit(&mut app, "Player", |o| o.transform.translation[0] = 3.0);
        assert_eq!(keep_these(&mut app, &["Player"]).0, "Kept Player");
        stop(&mut app);
        let kept = data(&mut app, "Player");
        assert_eq!((kept.transform.translation[0], kept.actor), (3.0, None));
    }

    /// What the game does to objects: attached, dimmed, made, destroyed.
    #[test]
    fn what_the_game_did_is_kept_but_for_what_only_runs() {
        let mut app = editor();
        play(&mut app);
        let (cup, ghost) = (find(&mut app, "Cup"), find(&mut app, "Ghost"));
        assert!(app.world().get::<ChildOf>(cup).is_some(), "carried");
        // In the world's place, not from its parent.
        assert_eq!(keep_these(&mut app, &["Cup"]).0, "Kept Cup");
        assert_eq!(keep_these(&mut app, &["Lamp"]).0, "Kept Lamp");
        // The class's own count isn't the level's.
        let (text, more) = keep_these(&mut app, &["Boss"]);
        assert_eq!((text.as_str(), more.as_str()), ("Nothing to keep: Boss is as before Play", ""));
        edit(&mut app, "Boss", |o| drop(o.actor.as_mut().unwrap().fields.insert("speed".into(), ron::Value::Number(3.0.into()))));
        assert_eq!(keep_these(&mut app, &["Boss"]).0, "Kept Boss");
        let (text, _) = keep_these(&mut app, &["Ghost"]);
        assert_eq!(text, "Not kept: Ghost, made by the game while playing");
        assert_eq!(keep_these(&mut app, &["Ghost", "Cup"]), ("Kept Cup".into(), "It stays as it is now when you stop\nNot kept: Ghost, made by the game while playing".into()));
        // Destroyed after it was kept.
        edit(&mut app, "Tray", |o| o.transform.translation[2] = 2.0);
        keep_these(&mut app, &["Tray"]);
        let tray = find(&mut app, "Tray");
        app.world_mut().insert_resource(Destroy(tray));
        app.update();
        app.update();
        assert!(app.world_mut().query::<&Name>().iter(app.world()).all(|name| name.as_str() != "Tray"), "gone");
        stop(&mut app);
        assert!(app.world().get_entity(ghost).is_err());
        let cup = Vec3::from(data(&mut app, "Cup").transform.translation);
        assert!(cup.abs_diff_eq(Vec3::new(-5.0, 1.5, 0.0), 1e-3), "{cup}");
        assert_eq!(data(&mut app, "Tray").transform.translation[2], 2.0);
        assert!(matches!(data(&mut app, "Lamp").kind, ObjectKind::PointLight { intensity: 0.25, .. }));
        assert_eq!(data(&mut app, "Boss").actor.unwrap().fields.get("speed"), Some(&ron::Value::Number(3.0.into())));
        let mut left = app.world_mut().query::<&Kept>();
        assert_eq!(left.iter(app.world()).count(), 0);
    }

    #[test]
    fn kept_twice_the_last_counts_and_a_locked_object_stays_where_it_was() {
        let mut app = editor();
        edit(&mut app, "Tray", |o| o.locked = true);
        app.update();
        play(&mut app);
        for to in [1.0, 2.0] {
            edit(&mut app, "Wall", |o| o.transform.translation[0] = to);
            keep_these(&mut app, &["Wall"]);
        }
        edit(&mut app, "Boss", |o| o.transform.translation[0] = 3.0);
        keep_these(&mut app, &["Boss"]);
        edit(&mut app, "Boss", |o| o.transform.translation[0] = 0.0);
        assert_eq!(keep_these(&mut app, &["Boss"]).0, "Nothing to keep: Boss is as before Play");
        edit(&mut app, "Boss", |o| o.transform.translation[0] = 4.0);
        edit(&mut app, "Tray", |o| {
            o.transform.translation[0] = 4.0;
            o.tags = vec!["Kept".into()];
        });
        keep_these(&mut app, &["Tray"]);
        // A part of an object isn't the level's by itself.
        let part = app.world_mut().spawn((Name::new("Handle"), Transform::default())).id();
        keep(app.world_mut(), &[part]);
        assert!(app.world().get::<Kept>(part).is_none());
        stop(&mut app);
        assert_eq!((x(&mut app, "Wall"), x(&mut app, "Boss")), (2.0, 0.0));
        let tray = data(&mut app, "Tray");
        assert_eq!((tray.transform.translation[0], tray.tags), (-5.0, vec!["Kept".to_owned()]));
    }

    /// The light baked into a static object or from a baked lamp is baked again,
    /// also on undo; for what moves, nothing is.
    #[test]
    fn only_what_has_baked_light_bakes_again() {
        let mut app = editor();
        let baking = |app: &mut App| app.world_mut().resource_mut::<BakeCountdown>().0.take().is_some();
        let moved = |app: &mut App, name: &str| {
            play(app);
            edit(app, name, |o| o.transform.translation[0] += 1.0);
            keep_these(app, &[name]);
            app.world_mut().resource_mut::<BakeCountdown>().0 = None;
            stop(app);
        };
        moved(&mut app, "Tray");
        assert!(!baking(&mut app));
        undo_or_redo(&mut app, MenuCommand::Undo);
        assert!(!baking(&mut app));
        moved(&mut app, "Wall");
        assert!(baking(&mut app));
        for command in [MenuCommand::Undo, MenuCommand::Redo] {
            undo_or_redo(&mut app, command);
            assert!(baking(&mut app), "{command:?}");
        }
    }

    fn press(app: &mut App, key_code: KeyCode) {
        key(app, key_code, ButtonState::Pressed);
        app.update();
        key(app, key_code, ButtonState::Released);
        app.update();
    }

    fn kept(app: &mut App) -> usize {
        let count = app.world_mut().query::<&Kept>().iter(app.world()).count();
        app.world_mut().run_system_once(|kept: Query<Entity, With<Kept>>, mut commands: Commands| {
            for object in &kept {
                commands.entity(object).remove::<Kept>();
            }
        }).unwrap();
        count
    }

    /// K is the game's while the player has the keys, the editor's else; nothing
    /// while typing or editing.
    #[test]
    fn k_keeps_only_while_the_keys_are_the_editors() {
        let mut app = editor();
        select(&mut app, &["Wall"]);
        press(&mut app, KeyCode::KeyK);
        assert_eq!(kept(&mut app), 0, "editing");
        play(&mut app);
        edit(&mut app, "Wall", |o| o.transform.translation[0] = 7.0);
        press(&mut app, KeyCode::KeyK);
        assert_eq!(kept(&mut app), 0, "the player has the keys");
        crate::menu::run(app.world_mut(), MenuCommand::Pause);
        assert!(is_held(app.world()));
        key(&mut app, KeyCode::KeyK, ButtonState::Pressed);
        app.update();
        assert!(!app.world().resource::<ButtonInput<KeyCode>>().pressed(KeyCode::KeyK), "the game never sees it");
        key(&mut app, KeyCode::KeyK, ButtonState::Released);
        app.update();
        assert_eq!(kept(&mut app), 1, "the editor holds the game");
        crate::menu::run(app.world_mut(), MenuCommand::Pause);

        crate::menu::run(app.world_mut(), MenuCommand::Detach);
        app.update();
        assert!(nos_engine::detached_view::is_view_detached(app.world()));
        select(&mut app, &["Wall"]);
        press(&mut app, KeyCode::KeyK);
        assert_eq!(kept(&mut app), 1, "detached");
        crate::menu::run(app.world_mut(), MenuCommand::Pause);
        app.update();
        press(&mut app, KeyCode::KeyK);
        assert_eq!(kept(&mut app), 1, "detached and held");
        key(&mut app, KeyCode::AltLeft, ButtonState::Pressed);
        press(&mut app, KeyCode::KeyK);
        key(&mut app, KeyCode::AltLeft, ButtonState::Released);
        assert_eq!(kept(&mut app), 0, "Alt+K is the view from the left");

        // Typing in a field.
        let mut contexts = app.world_mut().query::<&mut EguiContext>();
        let ctx = contexts.single_mut(app.world_mut()).unwrap().get_mut().clone();
        for _ in 0..2 {
            let _ = ctx.run(default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| ui.text_edit_singleline(&mut String::new()).request_focus());
            });
        }
        app.world_mut().resource_mut::<EditorState>().typing = true;
        press(&mut app, KeyCode::KeyK);
        assert_eq!(kept(&mut app), 0, "typing");
    }

    /// The level isn't written while playing, kept or not; after Stop it's saved
    /// with what was kept.
    #[test]
    fn a_save_waits_for_stop_and_has_whats_kept() {
        let file = std::env::temp_dir().join(format!("nos_keep_{}.level.ron", std::process::id()));
        let mut app = editor();
        play(&mut app);
        edit(&mut app, "Wall", |o| o.transform.translation[0] = 7.0);
        keep_these(&mut app, &["Wall"]);
        app.world_mut().send_event(LevelCommand::Save(file.clone()));
        app.update();
        assert!(!file.exists(), "refused while playing");
        stop(&mut app);
        app.world_mut().send_event(LevelCommand::Save(file.clone()));
        app.update();
        app.update();
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        let saved: nos_engine::level::Level = ron::from_str(&text).unwrap();
        let wall = saved.objects.iter().find(|o| o.name == "Wall").unwrap();
        assert_eq!(wall.transform.translation[0], 7.0);
        assert!(saved.objects.iter().all(|o| o.name != "Ghost"));
        assert!(!history(&app).1, "saved");
    }

    // What's in the middle of an edit as play stops.

    /// What the panels are given, and which of them is drawn.
    #[derive(Resource, Default)]
    struct Panels {
        level_settings: bool,
        events: Vec<egui::Event>,
    }

    /// Properties (or Level Settings) drawn each frame, as the dock does, and what
    /// runs after the panels.
    fn draw_panels(world: &mut World) {
        let ctx = context(world);
        let panels = std::mem::take(&mut *world.resource_mut::<Panels>());
        world.resource_mut::<Panels>().level_settings = panels.level_settings;
        let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 1600.0)));
        let _ = ctx.run(egui::RawInput { events: panels.events, screen_rect, ..default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| match panels.level_settings {
                true => crate::details::world_settings_tab(ui, world),
                false => crate::details::details_tab(ui, world),
            });
        });
        world.run_system_cached(crate::colour_picker::end_colour_picker).unwrap();
        world.run_system_cached(crate::menu::note_open_menus).unwrap();
    }

    fn context(world: &mut World) -> egui::Context {
        world.query::<&mut EguiContext>().single_mut(world).unwrap().get_mut().clone()
    }

    /// The editor playing, with its panels, `object` selected.
    fn editor_with_panels(object: &str) -> App {
        let mut app = editor();
        context(app.world_mut()).set_fonts(theme::fonts());
        app.init_resource::<Panels>().init_resource::<crate::colour_picker::PickedNow>();
        app.add_systems(Last, draw_panels);
        play(&mut app);
        select(&mut app, &[object]);
        app.update();
        app.update();
        app
    }

    fn input(app: &mut App, events: Vec<egui::Event>) {
        app.world_mut().resource_mut::<Panels>().events = events;
        app.update();
    }

    fn button(at: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() }
    }

    /// Where the value of the row called `row` starts.
    fn value_at(app: &mut App, row: &str) -> egui::Pos2 {
        let ctx = context(app.world_mut());
        let place = crate::property_menu::value_place_of(&ctx, row).unwrap_or_else(|| panic!("no {row}"));
        egui::pos2(place.left() + 10.0, place.center().y)
    }

    /// Stop by its key, as by hand: it stops before the frame's panels are drawn.
    fn stop_by_key(app: &mut App) {
        assert!(!app.world().resource::<EditorState>().typing, "the Esc would be the box's");
        press(app, KeyCode::Escape);
        assert_eq!(*app.world().resource::<State<EngineMode>>().get(), EngineMode::Editing);
    }

    fn open_picker(app: &mut App, swatch: &str) {
        crate::colour_picker::open_of(&context(app.world_mut()), swatch);
        app.update();
        app.update();
    }

    /// The picker's wheel dragged to `colour`.
    fn pick(app: &mut App, colour: [f32; 3]) {
        let ctx = context(app.world_mut());
        let mut pick = crate::colour_picker::current(&ctx).expect("open");
        pick.set_rgb(colour);
        crate::colour_picker::store(&ctx, Some(pick));
        app.update();
    }

    fn ok(app: &mut App) {
        let ctx = context(app.world_mut());
        let mut pick = crate::colour_picker::current(&ctx).expect("open");
        pick.end = Some(crate::colour_picker::End::Ok);
        crate::colour_picker::store(&ctx, Some(pick));
        app.update();
        assert!(!crate::colour_picker::is_open(&ctx));
    }

    fn lamp_colour(app: &mut App) -> [f32; 3] {
        match data(app, "Lamp").kind {
            ObjectKind::PointLight { color, .. } => color,
            other => panic!("{other:?}"),
        }
    }

    const RED: [f32; 3] = [1.0, 0.0, 0.0];
    const BLUE: [f32; 3] = [0.0, 0.0, 1.0];

    #[test]
    fn a_colour_picked_again_after_it_was_kept_goes_and_the_kept_one_is_a_step() {
        let mut app = editor_with_panels("Lamp");
        let before = lamp_colour(&mut app);
        open_picker(&mut app, "light_colour");
        pick(&mut app, RED);
        crate::menu::run(app.world_mut(), MenuCommand::KeepChanges);
        app.update();
        assert!(!crate::colour_picker::is_open(&context(app.world_mut())), "as OK");
        open_picker(&mut app, "light_colour");
        pick(&mut app, BLUE);
        assert_eq!(lamp_colour(&mut app), BLUE);
        stop_by_key(&mut app);
        app.update();
        assert!(!crate::colour_picker::is_open(&context(app.world_mut())));
        assert_eq!(lamp_colour(&mut app), RED);
        assert_eq!(history(&app), (Some("Keep Changes".into()), true));
        undo_or_redo(&mut app, MenuCommand::Undo);
        assert_eq!(lamp_colour(&mut app), before);
    }

    #[test]
    fn a_colour_being_picked_as_play_stops_goes() {
        let mut app = editor_with_panels("Lamp");
        let before = level_before(&mut app);
        // Level Settings has no colours since the sun, ambient light and fog
        // are objects: a light's and a Height Fog's.
        for swatch in ["light_colour"] {
            app.update();
            open_picker(&mut app, swatch);
            pick(&mut app, RED);
            ok(&mut app);
            open_picker(&mut app, swatch);
            pick(&mut app, BLUE);
            stop_by_key(&mut app);
            unchanged(&mut app, &before, swatch);
            play(&mut app);
        }
    }

    /// The level's objects and settings as they were as play started.
    fn level_before(app: &mut App) -> (Vec<LevelObjectData>, EnvironmentData) {
        let mut objects: Vec<_> = app.world_mut().query::<(Entity, &LevelObject)>().iter(app.world()).map(|(e, _)| e).collect();
        objects.retain(|object| before_play(app.world(), *object).is_some());
        let mut data: Vec<_> = objects.iter().map(|object| before_play(app.world(), *object).unwrap().clone()).collect();
        data.sort_by(|a, b| a.name.cmp(&b.name));
        (data, app.world().resource::<NosEnvironment>().into())
    }

    /// The level is as `before`, and stays so; nothing to undo or save.
    fn unchanged(app: &mut App, before: &(Vec<LevelObjectData>, EnvironmentData), what: &str) {
        for _ in 0..3 {
            app.update();
        }
        let mut objects = level(app);
        objects.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(objects, before.0, "{what}");
        assert_eq!(EnvironmentData::from(app.world().resource::<NosEnvironment>()), before.1, "{what}");
        assert_eq!(history(app), (None, false), "{what}");
    }

    /// The mouse held on a number, a slider or a check box as play stops: what it
    /// does next isn't the level's.
    #[test]
    fn a_value_held_by_the_mouse_as_play_stops_goes() {
        for (object, row) in [("Lamp", "Brightness"), ("Crate", "Friction"), ("Lamp", "Flickers")] {
            let mut app = editor_with_panels(object);
            let before = level_before(&mut app);
            let at = value_at(&mut app, row);
            let step = egui::vec2(20.0, 0.0);
            let drags = row != "Flickers";
            input(&mut app, vec![egui::Event::PointerMoved(at)]);
            input(&mut app, vec![button(at, true)]);
            if drags {
                let was = data(&mut app, object);
                input(&mut app, vec![egui::Event::PointerMoved(at + step)]);
                input(&mut app, vec![egui::Event::PointerMoved(at + step * 2.0)]);
                assert_ne!(data(&mut app, object), was, "{row} follows the mouse");
            }
            stop_by_key(&mut app);
            let to = if drags { at + step * 4.0 } else { at };
            input(&mut app, vec![egui::Event::PointerMoved(to)]);
            input(&mut app, vec![button(to, false)]);
            unchanged(&mut app, &before, row);
            // The next click is a click again.
            let was = data(&mut app, "Lamp");
            if row == "Flickers" {
                let at = value_at(&mut app, row);
                for event in [egui::Event::PointerMoved(at), button(at, true), button(at, false)] {
                    input(&mut app, vec![event]);
                }
                assert_ne!(data(&mut app, "Lamp").flicker, was.flicker);
            }
        }
    }

    /// A number typed but not entered as play stops (by the game, as Esc is the
    /// box's): more typed and Enter enter nothing.
    #[test]
    fn a_number_being_typed_as_play_stops_goes() {
        let mut app = editor_with_panels("Lamp");
        let before = level_before(&mut app);
        let at = value_at(&mut app, "Brightness");
        for event in [egui::Event::PointerMoved(at), button(at, true), button(at, false), egui::Event::Text("9".into())] {
            input(&mut app, vec![event]);
        }
        assert!(app.world().resource::<EditorState>().typing);
        crate::menu::run(app.world_mut(), MenuCommand::Stop);
        app.update();
        let enter = |pressed| egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers: default() };
        input(&mut app, vec![egui::Event::Text("9".into())]);
        input(&mut app, vec![enter(true)]);
        input(&mut app, vec![enter(false)]);
        assert!(!app.world().resource::<EditorState>().typing);
        unchanged(&mut app, &before, "Brightness");
    }

    /// [`let_go`] on a number box that stays where it is (Properties' change as play
    /// stops, with the line above them gone).
    #[test]
    fn a_number_let_go_of_neither_follows_the_mouse_nor_takes_whats_typed() {
        let at = egui::pos2(20.0, 20.0);
        let frame = |ctx: &egui::Context, value: &mut f32, event: egui::Event| {
            let _ = ctx.run(egui::RawInput { events: vec![event], ..default() }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| ui.add(egui::DragValue::new(value)));
            });
        };
        let moved = |x: f32| egui::Event::PointerMoved(at + egui::vec2(x, 0.0));
        let enter = egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: default() };
        let typed = || egui::Event::Text("9".into());
        for (during, after) in [
            (vec![moved(0.0), button(at, true), moved(20.0), moved(40.0)], vec![moved(60.0), button(at, false)]),
            (vec![moved(0.0), button(at, true), button(at, false), typed()], vec![typed(), enter]),
        ] {
            for lets_go in [false, true] {
                let ctx = egui::Context::default();
                let mut value = 2.0;
                frame(&ctx, &mut value, moved(0.0));
                during.iter().for_each(|event| frame(&ctx, &mut value, event.clone()));
                assert_ne!(value, 2.0);
                value = 2.0; // Stop puts it back
                if lets_go {
                    let_go(&ctx);
                }
                after.iter().for_each(|event| frame(&ctx, &mut value, event.clone()));
                assert_eq!(value == 2.0, lets_go, "{value}");
            }
        }
    }

    /// Asked for while playing and done in a later frame: an asset put in the level,
    /// a row's Reset.
    #[test]
    fn what_waits_for_a_later_frame_as_play_stops_goes() {
        let mut app = editor_with_panels("Lamp");
        let before = level_before(&mut app);
        let ctx = context(app.world_mut());
        app.world_mut().resource_mut::<EditorState>().placing = Some(crate::content::Placing { path: "Meshes/sofa.glb".into(), pixel: None, animated: false });
        crate::property_menu::open_menu_of(&ctx, "Brightness");
        app.update();
        app.update();
        crate::property_menu::choose_in_open_menu(&ctx, crate::property_menu::Action::Reset);
        crate::menu::run(app.world_mut(), MenuCommand::Stop);
        app.update();
        assert!(app.world().resource::<EditorState>().placing.is_none());
        unchanged(&mut app, &before, "Reset");
    }

    /// An edit still going on as Play starts is the level's, as a step of its own.
    #[test]
    fn an_edit_going_on_as_play_starts_is_a_step() {
        let mut app = editor();
        app.world_mut().resource_mut::<ButtonInput<MouseButton>>().press(MouseButton::Left);
        app.update();
        edit(&mut app, "Wall", |o| o.transform.translation[0] = 9.0);
        app.update();
        assert_eq!(history(&app), (None, false), "the mouse is still down");
        play(&mut app);
        edit(&mut app, "Wall", |o| o.transform.translation[0] = 12.0);
        app.world_mut().resource_mut::<ButtonInput<MouseButton>>().release(MouseButton::Left);
        stop(&mut app);
        app.update();
        assert_eq!(x(&mut app, "Wall"), 9.0);
        assert!(history(&app).0.is_some() && history(&app).1, "{:?}", history(&app));
        undo_or_redo(&mut app, MenuCommand::Undo);
        assert_eq!(x(&mut app, "Wall"), 5.0);
    }
}
