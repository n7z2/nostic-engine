//! Moving what's playing: the move, rotate and scale tools while detached or
//! simulating, and Location, Rotation and Scale in Properties (Unreal: the same in
//! Simulate In Editor). It goes back on Stop unless it was kept (`keep`).
//!
//! What's dragged is held ([`set_object_held`]): physics and the character movement
//! leave it alone, and it goes on from where it was let go of, from standing still.
//! Held from the first move until the mouse button is up, or the drag ends otherwise:
//! the player gets the keys and mouse, play stops, a tool is chosen, another program
//! gets the keys. Nothing is looked at in frames in which nothing is held.

use bevy::{ecs::system::SystemState, input::InputSystem, prelude::*, window::WindowFocused};
use bevy_egui::EguiContext;
use nos_engine::{
    actor::set_part_transform,
    game_window::GameWindow,
    level::{apply_object, object_data, ObjectComponent, TransformData},
    prelude::*,
    teleport::{set_object_held, teleport},
};

use crate::{
    details::is_playing,
    detach::view_is_the_editors,
    keep,
};

/// What's held for the drag going on; there only during one.
#[derive(Resource, Default)]
struct InHand(Vec<Entity>);

pub fn build(app: &mut App) {
    app.add_event::<WindowFocused>().add_systems(
        PreUpdate,
        (
            release_as_focus_goes
                .after(InputSystem)
                .run_if(on_event::<WindowFocused>.and(view_is_the_editors.or(resource_exists::<InHand>))),
            let_go_once_released.run_if(resource_exists::<InHand>),
        )
            .chain(),
    );
}

/// Puts an object, or a part of one, at `to` (its `Transform`). While playing it's
/// held until the mouse button is up. A component of an object is put there in its
/// object's data while editing (so it's saved and undone with it,
/// [`move_component`]); while playing until Stop, as a part.
pub fn put(world: &mut World, object: Entity, to: Transform) {
    let Ok(mut entity) = world.get_entity_mut(object) else { return };
    if !is_playing(entity.world()) {
        if entity.contains::<ObjectComponent>() {
            move_component(world, object, to);
        } else {
            entity.insert(to);
        }
    } else if entity.contains::<LevelObject>() {
        hold(world, object);
        teleport(world, object, to, false);
    } else {
        set_part_transform(world, object, to);
    }
}

/// Moves a component of an object to `to`, its place from the object, in the object's
/// data (`LevelObjectData::components`): what the viewport's gizmo does to the
/// component chosen in Properties, as Unreal's moves a selected component. False if
/// it isn't one of the level's components.
pub fn move_component(world: &mut World, component: Entity, to: Transform) -> bool {
    let (Some(name), Some(owner)) = (world.get::<ObjectComponent>(component).map(|c| c.name.clone()), nos_engine::level::components::owner_of(world, component)) else {
        return false;
    };
    // From the point it's at, if it's at one, as its data keeps it.
    let to = nos_engine::actor::level_offset(world.entity(component), to);
    let Some(mut data) = world.get_entity(owner).ok().and_then(object_data) else { return false };
    let Some(placed) = data.components.iter_mut().find(|c| c.name == name) else { return false };
    let to = TransformData::from(&to);
    if placed.transform == to {
        return true;
    }
    placed.transform = to;
    apply_object(world, owner, &data)
}

fn hold(world: &mut World, object: Entity) {
    let mut in_hand = world.get_resource_or_init::<InHand>();
    if !in_hand.0.contains(&object) {
        in_hand.0.push(object);
        set_object_held(world, object, true);
    }
}

/// Lets go of what's held, if anything is; gives whether.
pub fn let_go(world: &mut World) -> bool {
    let Some(InHand(objects)) = world.remove_resource::<InHand>() else { return false };
    for object in objects {
        set_object_held(world, object, false);
    }
    true
}

/// Ends a drag whatever the mouse does: the panels take its button for up until it's
/// pressed again.
pub fn end_drag(world: &mut World) {
    if let_go(world) {
        keep::let_go_of_panels(world);
    }
}

/// Another program got the keys (Alt+Tab): the mouse button may go up over that one,
/// and isn't told of here. So a drag ends, while editing too, where it's an undo step.
/// (Not as the game's own window loses them: no drag is there.)
#[allow(clippy::type_complexity)]
fn release_as_focus_goes(world: &mut World, focus: &mut SystemState<(EventReader<WindowFocused>, Query<(), With<GameWindow>>)>) {
    let (mut focus, games) = focus.get_mut(world);
    if focus.read().all(|event| event.focused || games.contains(event.window)) {
        return;
    }
    let_go(world);
    if keep::release_mouse(world) {
        if let Some(mut buttons) = world.get_resource_mut::<ButtonInput<MouseButton>>() {
            buttons.release(MouseButton::Left); // the history waits for it
        }
    }
}

fn let_go_once_released(world: &mut World) {
    let mut contexts = world.query::<&mut EguiContext>();
    if !contexts.iter_mut(world).any(|mut context| context.get_mut().input(|i| i.pointer.any_down())) {
        let_go(world);
    }
}

#[cfg(test)]
mod tests {
    use bevy_egui::egui;
    use nos_engine::{
        pause::is_held,
        render::NosRenderTarget,
        teleport::is_object_held,
        testing::{run, stop},
        widget::PictureCursor,
    };
    use transform_gizmo_egui::config::GizmoModeKind;

    use super::*;
    use crate::{
        camera::EditorCamera,
        gizmo::GizmoSettings,
        keep::tests::{Destroy, data, edit, editor, find, history, keep_these, level, play, select, undo_or_redo, x},
        menu::{self, MenuCommand},
        ui::{EditorState, ViewportTexture},
        viewport::ViewportSettings,
    };

    /// What the mouse does in the viewport next.
    #[derive(Resource, Default)]
    struct Mouse(Vec<egui::Event>);

    const SCREEN: egui::Vec2 = egui::vec2(800.0, 600.0);

    /// The viewport drawn each frame, as the dock does.
    fn draw_viewport(world: &mut World) {
        let ctx = world.query::<&mut EguiContext>().single_mut(world).unwrap().get_mut().clone();
        let events = std::mem::take(&mut world.resource_mut::<Mouse>().0);
        let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN));
        let _ = ctx.run(egui::RawInput { events, screen_rect, ..default() }, |ctx| {
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                world.run_system_cached_with(crate::ui::ui_viewport, ui).unwrap();
            });
        });
    }

    /// The level of `keep`'s tests with a viewport, playing with the view detached,
    /// seen from 12 m in front of the crate.
    fn detached() -> App {
        let mut app = editor();
        context(&mut app).set_fonts(crate::theme::fonts());
        app.init_resource::<Mouse>()
            .init_resource::<PictureCursor>()
            .init_resource::<GizmoSettings>()
            .init_resource::<ViewportSettings>()
            .insert_resource(ViewportTexture(egui::TextureId::default()))
            .insert_resource(NosRenderTarget {
                image: default(), size: UVec2::new(800, 600), shown_at: UVec2::new(800, 600), scale: 1.0, screen: default(),
            });
        app.init_resource::<bevy::render::camera::ManualTextureViews>().init_resource::<Assets<Image>>();
        app.add_event::<bevy::window::WindowResized>()
            .add_event::<bevy::window::WindowCreated>()
            .add_event::<bevy::window::WindowScaleFactorChanged>()
            .add_event::<AssetEvent<Image>>();
        app.add_systems(PostUpdate, bevy::render::camera::camera_system).add_systems(Last, draw_viewport);
        play(&mut app);
        menu::run(app.world_mut(), MenuCommand::Detach);
        let mut cameras = app.world_mut().query_filtered::<&mut Transform, With<EditorCamera>>();
        *cameras.single_mut(app.world_mut()).unwrap() = Transform::from_xyz(0.0, 3.0, 12.0);
        app.update();
        app.update();
        app
    }

    fn context(app: &mut App) -> egui::Context {
        app.world_mut().query::<&mut EguiContext>().single_mut(app.world_mut()).unwrap().get_mut().clone()
    }

    /// Where the middle of `object` is in the viewport: the gizmo's own.
    fn seen(app: &mut App, name: &str) -> egui::Pos2 {
        let object = find(app, name);
        seen_entity(app, object)
    }

    fn seen_entity(app: &mut App, object: Entity) -> egui::Pos2 {
        let at = app.world().get::<GlobalTransform>(object).unwrap().translation();
        let mut cameras = app.world_mut().query_filtered::<(&Camera, &GlobalTransform), With<EditorCamera>>();
        let (camera, view) = cameras.single(app.world()).unwrap();
        let on = (camera.clip_from_view() * view.compute_matrix().inverse()).project_point3(at);
        egui::pos2((on.x + 1.0) * 0.5 * SCREEN.x, (1.0 - on.y) * 0.5 * SCREEN.y)
    }

    fn mouse(app: &mut App, event: egui::Event) {
        app.world_mut().resource_mut::<Mouse>().0.push(event);
        app.update();
    }

    fn button(app: &mut App, at: egui::Pos2, pressed: bool) {
        mouse(app, egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: default() });
    }

    /// Takes the gizmo of `name` by its middle and drags it `by` pixels, still held.
    fn drag(app: &mut App, name: &str, by: egui::Vec2) -> egui::Pos2 {
        drag_from(app, name, egui::Vec2::ZERO, by)
    }

    /// [`drag`], by the handle that far from its middle.
    fn drag_from(app: &mut App, name: &str, handle: egui::Vec2, by: egui::Vec2) -> egui::Pos2 {
        select(app, &[name]);
        app.update();
        let at = seen(app, name) + handle;
        mouse(app, egui::Event::PointerMoved(at));
        let at = seen(app, name) + handle; // it may be falling
        mouse(app, egui::Event::PointerMoved(at));
        button(app, at, true);
        for step in 1..=4 {
            mouse(app, egui::Event::PointerMoved(at + by * step as f32 / 4.0));
        }
        app.update();
        at + by
    }

    fn held(app: &mut App) -> Vec<String> {
        let mut query = app.world_mut().query::<(Entity, &Name)>();
        let all: Vec<_> = query.iter(app.world()).map(|(e, n)| (e, n.to_string())).collect();
        all.into_iter().filter(|(e, _)| is_object_held(app.world(), *e)).map(|(_, n)| n).collect()
    }

    /// Nothing held, and nothing to look at in the next frames.
    fn nothing_held(app: &mut App) {
        assert_eq!(held(app), Vec::<String>::new());
        assert!(!app.world().contains_resource::<InHand>());
    }

    fn place(app: &mut App, name: &str) -> Vec3 {
        data(app, name).transform.translation.into()
    }

    const UP_RIGHT: egui::Vec2 = egui::vec2(120.0, -100.0);

    /// With the component chosen in Properties, the gizmo moves it, not its object: in
    /// the object's data, so saved and undone with it. The object chosen again moves.
    #[test]
    fn the_gizmo_moves_the_component_chosen_in_properties() {
        let mut app = detached();
        stop(&mut app);
        let mut cameras = app.world_mut().query_filtered::<&mut Transform, With<EditorCamera>>();
        *cameras.single_mut(app.world_mut()).unwrap() = Transform::from_xyz(0.0, 3.0, 12.0);
        app.update();
        let crate_ = find(&mut app, "Crate");
        let mut with_light = data(&mut app, "Crate");
        let name = with_light.add_component("Point Light").unwrap();
        with_light.components[0].transform.translation = [0.0, 1.0, 0.0];
        assert!(nos_engine::level::apply_object(app.world_mut(), crate_, &with_light));
        select(&mut app, &["Crate"]);
        app.world_mut().resource_mut::<EditorState>().component = Some((crate_, name));
        app.update();
        app.update();
        app.world_mut().resource_mut::<ButtonInput<MouseButton>>().press(MouseButton::Left);
        let light = nos_engine::level::components::component_entities(app.world(), crate_)[0];
        let at = seen_entity(&mut app, light);
        mouse(&mut app, egui::Event::PointerMoved(at));
        mouse(&mut app, egui::Event::PointerMoved(at));
        button(&mut app, at, true);
        for step in 1..=4 {
            mouse(&mut app, egui::Event::PointerMoved(at + UP_RIGHT * step as f32 / 4.0));
        }
        app.update();
        button(&mut app, at + UP_RIGHT, false);
        app.world_mut().resource_mut::<ButtonInput<MouseButton>>().release(MouseButton::Left);
        app.update();
        app.update();
        let moved = data(&mut app, "Crate");
        assert_eq!(moved.transform, with_light.transform, "the object stays");
        // (Seen from in front, the handle in its middle is the one towards the camera.)
        let from_it = Vec3::from(moved.components[0].transform.translation);
        assert!(from_it.distance(Vec3::Y) > 1.0, "the light moved from where it was on its object: {from_it}");
        let local = app.world().get::<Transform>(light).unwrap().translation;
        assert_eq!(local.to_array(), moved.components[0].transform.translation, "as its data");
        assert!(!move_component(app.world_mut(), crate_, Transform::IDENTITY), "the object isn't a component");
        undo_or_redo(&mut app, MenuCommand::Undo);
        assert_eq!(data(&mut app, "Crate").components[0].transform.translation, [0.0, 1.0, 0.0], "undone as one step");
    }

    #[test]
    fn the_gizmo_moves_whats_playing_and_it_goes_on_from_there() {
        let mut app = detached();
        let before = place(&mut app, "Crate");
        nothing_held(&mut app);
        let end = drag(&mut app, "Crate", UP_RIGHT);
        let there = place(&mut app, "Crate");
        assert!(there.x > before.x + 1.0 && there.y > before.y + 1.0, "{before} {there}");
        assert_eq!(held(&mut app), ["Crate"]);
        assert!(app.world().resource::<EditorState>().pending_pick.is_none(), "a click on the gizmo picks nothing");
        run(&mut app, 1.0);
        assert!(place(&mut app, "Crate").distance(there) < 1e-3, "held still as long as the button is down");

        button(&mut app, end, false);
        app.update();
        nothing_held(&mut app);
        assert!(app.world().resource::<EditorState>().pending_pick.is_none());
        run(&mut app, 2.5);
        let landed = place(&mut app, "Crate");
        assert!((landed.y - 0.5).abs() < 0.05 && (landed.x - there.x).abs() < 0.6, "fell from there: {landed}");

        stop(&mut app);
        app.update();
        assert_eq!(place(&mut app, "Crate"), Vec3::new(0.0, 4.0, 0.0));
        assert_eq!(history(&app), (None, false));
    }

    #[test]
    fn it_works_in_both_pauses_and_goes_on_after() {
        for by_editor in [true, false] {
            let mut app = detached();
            match by_editor {
                true => menu::run(app.world_mut(), MenuCommand::Pause),
                false => nos_engine::pause::set_paused(app.world_mut(), true),
            }
            app.update();
            assert_eq!(is_held(app.world()), by_editor);
            let end = drag(&mut app, "Crate", UP_RIGHT);
            let there = place(&mut app, "Crate");
            assert!(there.x > 1.0, "{there}");
            if by_editor {
                // A frame at a time, still in the hand.
                for _ in 0..3 {
                    menu::run(app.world_mut(), MenuCommand::Step);
                    app.update();
                }
                assert!(place(&mut app, "Crate").distance(there) < 1e-3);
            }
            button(&mut app, end, false);
            run(&mut app, 0.5);
            nothing_held(&mut app);
            assert!(place(&mut app, "Crate").distance(there) < 1e-3, "paused still");
            match by_editor {
                true => menu::run(app.world_mut(), MenuCommand::Pause),
                false => nos_engine::pause::set_paused(app.world_mut(), false),
            }
            run(&mut app, 2.5);
            assert!((place(&mut app, "Crate").y - 0.5).abs() < 0.05);
        }
    }

    /// Stop, F8, another tool, another selection, the object destroyed: nothing stays
    /// held, and the mouse, still down, moves nothing more.
    #[test]
    fn a_drag_ended_any_way_lets_go() {
        type End = fn(&mut App);
        let ends: [(&str, End); 7] = [
            ("Stop", |app| menu::run(app.world_mut(), MenuCommand::Stop)),
            ("the game ends", |app| app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Editing)),
            ("F8", |app| menu::run(app.world_mut(), MenuCommand::Detach)),
            ("another tool", |app| app.world_mut().resource_mut::<GizmoSettings>().kind = GizmoModeKind::Rotate),
            ("another selection", |app| select(app, &["Wall"])),
            ("another program", lose_focus),
            ("destroyed", |app| {
                let object = find(app, "Crate");
                app.insert_resource(Destroy(object)); // by a class of the game
            }),
        ];
        for (what, end) in ends {
            let mut app = detached();
            let at = drag(&mut app, "Crate", UP_RIGHT);
            assert_eq!(held(&mut app), ["Crate"], "{what}");
            let wall = x(&mut app, "Wall");
            end(&mut app);
            app.update();
            app.update();
            nothing_held(&mut app);
            let stopped = *app.world().resource::<State<EngineMode>>().get() == EngineMode::Editing;
            mouse(&mut app, egui::Event::PointerMoved(at + egui::vec2(80.0, 0.0)));
            app.update();
            nothing_held(&mut app);
            assert_eq!(x(&mut app, "Wall"), wall, "{what}: not the mouse's");
            button(&mut app, at, false);
            if !stopped {
                stop(&mut app);
            }
            run(&mut app, 0.1);
            nothing_held(&mut app);
            assert_eq!(place(&mut app, "Crate"), Vec3::new(0.0, 4.0, 0.0), "{what}");
            assert_eq!(history(&app), (None, false), "{what}");
        }
    }

    /// Alt+Tab: the button, still down, goes up where the editor isn't told.
    fn lose_focus(app: &mut App) {
        app.world_mut().send_event(WindowFocused { window: Entity::PLACEHOLDER, focused: false });
    }

    /// While editing, the same ends the drag as one finished undo step.
    #[test]
    fn a_drag_while_editing_ends_as_another_program_gets_the_keys() {
        let mut app = detached();
        stop(&mut app);
        let mut cameras = app.world_mut().query_filtered::<&mut Transform, With<EditorCamera>>();
        *cameras.single_mut(app.world_mut()).unwrap() = Transform::from_xyz(0.0, 3.0, 12.0);
        app.update();
        app.world_mut().resource_mut::<ButtonInput<MouseButton>>().press(MouseButton::Left);
        let at = drag(&mut app, "Crate", egui::vec2(60.0, 0.0));
        let there = x(&mut app, "Crate");
        assert!(there > 0.5, "{there}");
        assert_eq!(history(&app), (None, false), "still held");
        lose_focus(&mut app);
        app.update();
        app.update();
        let step = history(&app);
        assert!(step.0.is_some() && step.1, "{step:?}");
        mouse(&mut app, egui::Event::PointerMoved(at + egui::vec2(80.0, 0.0)));
        app.update();
        assert_eq!((x(&mut app, "Crate"), history(&app)), (there, step));
        undo_or_redo(&mut app, MenuCommand::Undo);
        assert_eq!((x(&mut app, "Crate"), history(&app).0), (0.0, None), "one step");
    }

    /// What a click or a box in the viewport asked for, taken.
    fn asked_for(app: &mut App) -> (Option<Vec2>, Option<Rect>) {
        let mut state = app.world_mut().resource_mut::<EditorState>();
        let pick = state.pending_pick.take().map(Vec2::round);
        (pick, state.pending_box.take().map(|b| Rect::from_corners(b.min.round(), b.max.round())))
    }

    /// The viewport while editing, nothing under the mouse but the picture.
    fn editing() -> App {
        let mut app = detached();
        stop(&mut app);
        app.update();
        select(&mut app, &["Crate"]);
        app.update();
        app
    }

    const CORNER: egui::Pos2 = egui::pos2(100.0, 80.0);

    /// Alt+Tab in the middle of a box or a click: neither, whatever the mouse does as
    /// it's back.
    #[test]
    fn a_box_or_click_another_program_cut_short_selects_nothing() {
        for moved in [egui::vec2(90.0, 70.0), egui::Vec2::ZERO] {
            for back_at in [CORNER + egui::vec2(200.0, 150.0), CORNER + egui::vec2(2.0, 1.0)] {
                let mut app = editing();
                let was = app.world().resource::<EditorState>().selected.clone();
                mouse(&mut app, egui::Event::PointerMoved(CORNER));
                button(&mut app, CORNER, true);
                mouse(&mut app, egui::Event::PointerMoved(CORNER + moved));
                lose_focus(&mut app);
                app.update();
                for _ in 0..2 {
                    mouse(&mut app, egui::Event::PointerMoved(back_at));
                    assert_eq!(asked_for(&mut app), (None, None));
                }
                // The button going up after all, as it's back over the editor.
                button(&mut app, back_at, false);
                assert_eq!(asked_for(&mut app), (None, None));
                assert_eq!(app.world().resource::<EditorState>().selected, was);
                // The next one is a click again.
                button(&mut app, CORNER, true);
                button(&mut app, CORNER, false);
                assert!(asked_for(&mut app).0.is_some());
            }
        }
    }

    #[test]
    fn a_click_picks_and_a_drag_boxes() {
        let mut app = editing();
        mouse(&mut app, egui::Event::PointerMoved(CORNER));
        // Held for a while, and pressed and let go of in one frame.
        button(&mut app, CORNER, true);
        app.update();
        assert_eq!(asked_for(&mut app), (None, None), "not before it's let go of");
        button(&mut app, CORNER, false);
        let click = (Some(Vec2::new(CORNER.x, CORNER.y)), None);
        assert_eq!(asked_for(&mut app), click);
        let press = |pressed| egui::Event::PointerButton { pos: CORNER, button: egui::PointerButton::Primary, pressed, modifiers: default() };
        app.world_mut().resource_mut::<Mouse>().0.extend([press(true), press(false)]);
        app.update();
        assert_eq!(asked_for(&mut app), click);
        app.update();
        assert_eq!(asked_for(&mut app), (None, None), "once");

        let end = CORNER + egui::vec2(90.0, 70.0);
        button(&mut app, CORNER, true);
        mouse(&mut app, egui::Event::PointerMoved(end));
        assert_eq!(asked_for(&mut app), (None, None));
        button(&mut app, end, false);
        assert_eq!(asked_for(&mut app), (None, Some(Rect::new(CORNER.x, CORNER.y, end.x, end.y))));
    }

    /// Resized by the arrow up: its solid shape follows once let go of, and
    /// Stop in the middle of it puts the size back.
    #[test]
    fn a_resize_ends_as_a_move_does() {
        for stops in [false, true] {
            let mut app = detached();
            app.world_mut().resource_mut::<GizmoSettings>().kind = GizmoModeKind::Scale;
            let end = drag_from(&mut app, "Crate", egui::vec2(0.0, -50.0), egui::vec2(0.0, -60.0));
            let size = data(&mut app, "Crate").transform.scale[1];
            assert!(size > 1.3, "{size}");
            assert_eq!(held(&mut app), ["Crate"]);
            if !stops {
                button(&mut app, end, false);
                run(&mut app, 2.5);
                nothing_held(&mut app);
                let landed = data(&mut app, "Crate").transform;
                assert_eq!(landed.scale[1], size);
                assert!((landed.translation[1] - size / 2.0).abs() < 0.05, "as tall as it looks: {landed:?}");
            }
            menu::run(app.world_mut(), MenuCommand::Stop);
            app.update();
            mouse(&mut app, egui::Event::PointerMoved(end + egui::vec2(40.0, 0.0)));
            app.update();
            nothing_held(&mut app);
            let back = data(&mut app, "Crate").transform;
            assert_eq!((back.scale, back.translation), ([1.0; 3], [0.0, 4.0, 0.0]));
            assert_eq!(history(&app), (None, false));
        }
    }

    /// F8 back to the player with the button still down, and detached again.
    #[test]
    fn a_drag_doesnt_go_on_after_the_player_had_the_mouse() {
        let mut app = detached();
        let at = drag(&mut app, "Wall", egui::vec2(-60.0, 0.0));
        let there = x(&mut app, "Wall");
        for _ in 0..2 {
            menu::run(app.world_mut(), MenuCommand::Detach);
            app.update();
            mouse(&mut app, egui::Event::PointerMoved(at + egui::vec2(90.0, 0.0)));
        }
        assert_eq!(x(&mut app, "Wall"), there);
        nothing_held(&mut app);
    }

    #[test]
    fn keep_changes_keeps_a_drag_as_far_as_it_was() {
        let mut app = detached();
        let before = level(&mut app).len();
        // Kept while dragged: as it was then.
        let end = drag(&mut app, "Wall", egui::vec2(-100.0, 0.0));
        let kept = x(&mut app, "Wall");
        assert!(kept < 4.5, "{kept}");
        assert_eq!(keep_these(&mut app, &["Wall"]).0, "Kept Wall");
        app.update();
        assert_eq!(held(&mut app), ["Wall"], "the drag goes on");
        mouse(&mut app, egui::Event::PointerMoved(end + egui::vec2(-50.0, 0.0)));
        app.update();
        assert!(x(&mut app, "Wall") < kept - 0.2);
        button(&mut app, end, false);
        app.update();
        // And one kept once let go of.
        let end = drag(&mut app, "Tray", egui::vec2(60.0, 0.0));
        button(&mut app, end, false);
        app.update();
        let tray = place(&mut app, "Tray");
        assert!(tray.distance(Vec3::new(-5.0, 1.0, 0.0)) > 0.3, "{tray}");
        keep_these(&mut app, &["Tray"]);
        stop(&mut app);
        app.update();
        assert!((x(&mut app, "Wall") - kept).abs() < 1e-4 && place(&mut app, "Tray").distance(tray) < 1e-4);
        assert_eq!(place(&mut app, "Crate"), Vec3::new(0.0, 4.0, 0.0));
        assert_eq!(level(&mut app).len(), before);
        assert_eq!(history(&app), (Some("Keep Changes".into()), true));
        undo_or_redo(&mut app, MenuCommand::Undo);
        assert_eq!((x(&mut app, "Wall"), place(&mut app, "Tray")), (5.0, Vec3::new(-5.0, 1.0, 0.0)));
        nothing_held(&mut app);
    }

    /// Two at once, from their shared middle; the second selected is in the air too.
    #[test]
    fn several_are_held_and_moved_together() {
        let mut app = detached();
        let objects = ["Crate", "Tray"];
        select(&mut app, &objects);
        app.update();
        let middle = |app: &mut App| {
            let (a, b) = (seen(app, "Crate"), seen(app, "Tray"));
            a + (b - a) / 2.0
        };
        menu::run(app.world_mut(), MenuCommand::Pause);
        app.update();
        app.update();
        let (a, b) = (place(&mut app, "Crate"), place(&mut app, "Tray"));
        // (The middle of two at one distance is seen in the middle. Seen from the side,
        // the handle there is the arrow towards the camera.)
        let at = middle(&mut app);
        mouse(&mut app, egui::Event::PointerMoved(at));
        mouse(&mut app, egui::Event::PointerMoved(at));
        button(&mut app, at, true);
        mouse(&mut app, egui::Event::PointerMoved(at + egui::vec2(80.0, 0.0)));
        app.update();
        assert_eq!(held(&mut app).len(), 2);
        let (a, b) = (place(&mut app, "Crate") - a, place(&mut app, "Tray") - b);
        assert!(a.length() > 0.5 && a.distance(b) < 1e-3, "{a} {b}");
        button(&mut app, at, false);
        app.update();
        nothing_held(&mut app);
    }

    #[test]
    fn properties_moves_what_physics_and_the_player_move() {
        let mut app = detached();
        edit(&mut app, "Crate", |o| o.transform.translation = [3.0, 2.0, 0.0]);
        edit(&mut app, "Player", |o| o.transform.translation = [-3.0, 0.0, 0.0]);
        // What's attached: from what it's attached to.
        edit(&mut app, "Cup", |o| o.transform.translation = [0.0, 2.0, 0.0]);
        run(&mut app, 2.0);
        nothing_held(&mut app);
        let landed = place(&mut app, "Crate");
        assert!((landed.y - 0.5).abs() < 0.05 && (landed.x - 3.0).abs() < 0.3, "{landed}");
        assert!(place(&mut app, "Player").distance(Vec3::new(-3.0, 0.0, 0.0)) < 0.05);
        assert!(place(&mut app, "Cup").distance(Vec3::new(0.0, 2.0, 0.0)) < 1e-3);
        // Another setting of what's falling doesn't put it back or stop it.
        edit(&mut app, "Crate", |o| o.transform.translation[1] = 5.0);
        run(&mut app, 0.5);
        let falling = place(&mut app, "Crate").y;
        edit(&mut app, "Crate", |o| o.tags = vec!["Seen".into()]);
        nothing_held(&mut app);
        run(&mut app, 0.1);
        assert!(place(&mut app, "Crate").y < falling - 0.3);
        stop(&mut app);
        app.update();
        assert_eq!(place(&mut app, "Crate"), Vec3::new(0.0, 4.0, 0.0));
        assert_eq!(place(&mut app, "Player"), Vec3::new(0.0, 0.0, 8.0));
        assert_eq!(history(&app), (None, false));
    }

    #[test]
    fn the_player_has_the_mouse_while_the_view_is_theirs() {
        let mut app = detached();
        menu::run(app.world_mut(), MenuCommand::Detach);
        app.update();
        let before = x(&mut app, "Wall");
        drag(&mut app, "Wall", UP_RIGHT);
        assert_eq!(x(&mut app, "Wall"), before);
        nothing_held(&mut app);
    }
}
