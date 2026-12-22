//! The examples in `docs/manual`, so they keep compiling and doing what the
//! manual says. When a page changes, change this too.

use bevy::{ecs::system::RunSystemOnce, prelude::*};
use nos_engine::{
    prelude::*,
    testing::{floor, run, test_app_with},
};
use serde::{Deserialize, Serialize};

/// Uses every example from Actor.md and ActorContext.md.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
#[require(Character)]
struct Example {
    on: bool,
    door: String,
    radio: String,
    /// Sound file or folder.
    knock_sound: String,
    whisper: String,
    scream: String,
    #[serde(skip)]
    events: Vec<String>,
    #[serde(skip)]
    spawned: Option<Entity>,
    #[serde(skip)]
    chasing: bool,
    #[serde(skip)]
    flicker: TimerHandle,
    #[serde(skip)]
    fuse: TimerHandle,
    #[serde(skip)]
    flickers: u32,
}

impl Actor for Example {
    fn on_begin(&mut self, ctx: &mut ActorContext) {
        // Actor.md: on_begin
        ctx.timers().after(0.2, Self::scare);

        // ActorContext.md: timers
        self.flicker = ctx.timers().every(0.1, Self::flicker);
        self.fuse = ctx.timers().after(10.0, Self::close_again);
        if let Some(left) = ctx.timers().remaining(self.fuse) {
            let shown = format!("{:.0}", left.ceil()); // a countdown on a widget
            assert_eq!(shown, "10");
        }
        assert!(ctx.timers().is_active(self.fuse) && TimerHandle::default().is_none());

        // ActorContext.md: settings (the test app has no player's file: nothing is written)
        ctx.settings().set_render_scale(0.4);
        ctx.settings().set_window_mode(WindowMode::Borderless);
        ctx.settings().apply();
        assert_eq!((ctx.settings().render_scale(), ctx.settings().window_mode()), (0.4, WindowMode::Borderless));
        // settings.screen_resolution, desktop_resolution, supported_resolutions
        let desktop = ctx.settings().desktop_resolution(); // zero: no screen in tests
        let window_sizes: Vec<UVec2> =
            ctx.settings().supported_resolutions().into_iter().filter(|s| s.x < desktop.x && s.y < desktop.y).collect();
        if let Some(&biggest) = window_sizes.last() {
            ctx.settings().set_screen_resolution(biggest);
        }
        // settings.set_frame_rate_limit, set_vsync_enabled, reset_to_defaults
        ctx.settings().set_frame_rate_limit(60.0);
        ctx.settings().set_vsync_enabled(false);
        assert!(ctx.settings().frame_rate_limit() == 60.0 && !ctx.settings().vsync_enabled());
        ctx.settings().reset_to_defaults();
        assert!(ctx.settings().vsync_enabled() && !ctx.settings().save(), "no file to save to");
        assert_eq!(ctx.settings().screen_resolution(), UVec2::new(1600, 900));

        // ActorContext.md: world.spawn
        let kind = ObjectKind::Mannequin;
        let at = Transform::from_translation(ctx.transform().location() + Vec3::X);
        self.spawned = ctx.world().spawn(&LevelObjectData::new("Ghost", at, kind));

        // ActorContext.md: CollisionVolume, physics.set_volume (it reaches the floor)
        let volume = CollisionVolume { filter: "Overlap Characters".into(), ..CollisionVolume::cuboid(Vec3::new(1.0, 1.35, 1.75)) };
        let volume = volume.at(Vec3::Y);
        assert!(volume.filter == "Overlap Characters" && volume.offset == [0.0, 1.0, 0.0]);
        let me = ctx.me();
        ctx.physics().set_volume(me, CollisionVolume::cuboid(Vec3::new(0.3, 1.0, 0.05)).at(Vec3::new(-0.1, 0.0, 0.0)));
    }

    // Actor.md: on_overlap_begin
    fn on_overlap_begin(&mut self, ctx: &mut ActorContext, other: Entity) {
        if Some(other) == ctx.world().player_pawn() {
            if let Some(door) = ctx.world().find(&self.door) {
                ctx.events().send(door, "close");
            }
        }
        self.events.push("overlap begin".into());
        // ActorContext.md: physics.overlapping, is_overlapping
        assert!(ctx.physics().is_overlapping(other));
        if !ctx.physics().overlapping().is_empty() {
            let me = ctx.me();
            assert_eq!(ctx.physics().overlapping_of(me), [other]);
        }
        if let Some(player) = ctx.world().player_pawn() {
            let _inside = ctx.physics().is_overlapping(player);
        }
        // ActorContext.md: physics.remove_volume
        let me = ctx.me();
        ctx.physics().remove_volume(me);
    }

    // Actor.md: on_overlap_end
    fn on_overlap_end(&mut self, ctx: &mut ActorContext, other: Entity) {
        if ctx.physics().overlapping().is_empty() {
            self.on = false; // the last one left
        }
        let _ = other;
        self.events.push("overlap end".into());
    }

    fn on_tick(&mut self, ctx: &mut ActorContext, dt: f32) {
        // ActorContext.md: settings
        if ctx.input().just_pressed(KeyCode::F10) {
            let scale = if ctx.settings().render_scale() < 1.0 { 1.0 } else { 0.4 };
            ctx.settings().set_render_scale(scale);
            ctx.settings().apply();
        }
        // Actor.md: on_tick
        let mut t = ctx.transform().get();
        t.rotate_y(1.0 * dt);
        ctx.transform().set(t);

        // ActorContext.md
        assert_eq!(dt, ctx.world().delta_seconds());
        let _glow = (ctx.world().time_seconds() * 3.0).sin() * 0.5 + 0.5;
        if ctx.input().is_down(KeyCode::KeyQ) || ctx.input().just_pressed(KeyCode::KeyQ) {}
        if let Some(door) = ctx.world().find(&self.door) {
            ctx.events().send(door, "open");
        }
        let me = ctx.me();
        let speed = ctx.components().get::<Character>(me).map_or(0.0, |c| c.walk_speed);
        assert!(speed > 0.0);
        if let Some(mut character) = ctx.components().get_mut::<Character>(me) {
            character.walk_speed = 4.0;
        }
        if let Some(player) = ctx.world().player_pawn() {
            if ctx.transform().distance_to(player) < 2.0 {
                ctx.events().send(me, "too_close");
            }
        }
        // ActorContext.md: nav, motion, movement
        if let Some(player) = ctx.world().player_pawn() {
            if !self.chasing {
                self.chasing = ctx.nav().move_to_object(player, 1.2) == MoveResult::Done;
            }
        }
        // ActorContext.md: sight, rendering
        if let Some(player) = ctx.world().player_pawn() {
            if ctx.rendering().was_drawn(0.2) && ctx.sight().has_line_to(player) {
                ctx.nav().stop(); // seen: freeze
            }
            if ctx.sight().has_line_to(player) {
                ctx.log().info("I see you");
            }
            let view = ctx.camera().view_point().translation;
            let _ = ctx.sight().has_line_from(view, me);
            let _ = ctx.rendering().was_drawn_of(player, 0.2);
        }
        let result = ctx.nav().move_to(Vec3::new(4.0, 0.0, -2.0), 0.5);
        assert_eq!(result, MoveResult::Done);
        self.chasing = false;
        ctx.nav().stop();
        if ctx.input().is_down(KeyCode::ArrowUp) {
            let ahead = ctx.transform().get().forward();
            ctx.motion().add_input(*ahead, 0.5); // half speed
        }
        let speed = ctx.movement().max_walk_speed();
        ctx.movement().set_max_walk_speed(speed * 1.0);
        if let Some(player) = ctx.world().player_pawn() {
            let speed = ctx.movement().max_walk_speed_of(player);
            ctx.movement().set_max_walk_speed_of(player, speed * 0.5);
        }
        assert_eq!(ctx.movement().max_walk_speed_of(me), ctx.movement().max_walk_speed());
        assert!(!ctx.movement().set_max_walk_speed_of(Entity::PLACEHOLDER, 1.0));
        if let Some(radio) = ctx.world().find(&self.radio) {
            ctx.sound().start(radio);
            ctx.sound().fade_out(radio, 1.0);
        }
        ctx.log().info("ticking");

        // ActorContext.md: physics.cast_ray and the view
        let view = ctx.camera().view_point();
        let end = view.translation + view.forward() * 2.5;
        if let Some(hit) = ctx.physics().cast_ray(view.translation, end, &[]) {
            if ctx.tags().has(hit.object, "Door") && ctx.input().just_pressed(KeyCode::KeyE) {
                ctx.events().send(hit.object, "use");
            }
        }
        let held = self.spawned.unwrap_or(Entity::PLACEHOLDER);
        let from = ctx.transform().location() + Vec3::Y;
        if let Some(hit) = ctx.physics().cast_ray(from, from + Vec3::NEG_Y * 3.0, &[held]) {
            let _height = hit.distance - 1.0;
            assert!(hit.distance <= 3.0 && hit.normal.y > 0.9, "the floor: {hit:?}");
            self.events.push("floor".into());
        }
        let _held_at = view.translation + view.forward() * 0.6;
        if let Some(ghost) = self.spawned {
            ctx.physics().set_collision_enabled(ghost, false);
            ctx.tags().add(ghost, "Held");
            ctx.tags().remove(ghost, "Held");
        }
        if let Some(bounds) = ctx.transform().bounds_of(me) {
            let _bottom = bounds.center.y - bounds.half_size.y;
        }
        // Room for a 30 cm box on the floor in front?
        let spot = ctx.transform().location() + Vec3::new(0.0, 0.16, -1.0);
        let _free = ctx.physics().overlap_box(spot, Vec3::splat(0.15), Quat::IDENTITY, &[]).is_empty();
        if let (Some(held), Some(view)) = (self.spawned, ctx.camera().object()) {
            // Carried below the middle of the view, half a metre ahead.
            ctx.transform().attach(held, view, Transform::from_xyz(0.0, -0.2, -0.5));
            ctx.transform().detach(held);
        }
    }

    // Actor.md: on_move_done
    fn on_move_done(&mut self, _ctx: &mut ActorContext, how: MoveEnd) {
        self.chasing = false;
        if how == MoveEnd::Blocked {
            // Something in the way: try again next frame.
        }
        self.events.push(format!("move {how:?}"));
    }

    fn on_event(&mut self, ctx: &mut ActorContext, name: &str, _from: Entity) {
        self.events.push(name.to_owned());
        match name {
            "lights_off" => self.on = false,
            "use" => self.used(ctx),
            _ => {}
        }
    }
}

impl Example {
    /// Actor.md: on_begin's timer.
    fn scare(&mut self, ctx: &mut ActorContext) {
        self.events.push("scare".into());
        ctx.sound().play(&self.scream);
        if let Some(ghost) = self.spawned.take() {
            ctx.world().despawn(ghost);
        }
    }

    /// ActorContext.md: timers.after
    fn close_again(&mut self, _ctx: &mut ActorContext) {
        self.on = false;
    }

    /// ActorContext.md: timers.every, timers.cancel
    fn flicker(&mut self, ctx: &mut ActorContext) {
        self.flickers += 1;
        if self.flickers == 2 {
            ctx.timers().cancel(self.flicker);
        }
    }

    /// Actor.md: on_event, "use" sent by the game's own E.
    fn used(&mut self, ctx: &mut ActorContext) {
        ctx.sound().play(&self.knock_sound);
        self.on = !self.on;
        if self.on {
            ctx.timers().after(2.0, Self::close_again);
        }
        let mut sound = SoundSource::once(&self.whisper);
        sound.volume = 0.5;
        sound.group = "Voice".into();
        ctx.sound().play_with(sound, SoundPlace::Everywhere);

        // ActorContext.md: screen.set_draw_mode, screen.set_show_flag
        if ctx.input().just_pressed(KeyCode::F6) {
            let next = if ctx.screen().draw_mode() == DrawMode::Wireframe { DrawMode::Lit } else { DrawMode::Wireframe };
            ctx.screen().set_draw_mode(next);
        }
        ctx.screen().set_draw_mode(DrawMode::LightingOnly);
        assert_eq!(ctx.screen().draw_mode(), DrawMode::LightingOnly);
        ctx.screen().set_draw_mode(DrawMode::Lit);
        ctx.screen().set_show_flag(ShowFlag::Fog, false);
        ctx.screen().set_show_flag(ShowFlag::Particles, false);
        assert!(!ctx.screen().show_flag(ShowFlag::Fog) && ctx.screen().show_flag(ShowFlag::Sky));
        ctx.screen().set_show_flag(ShowFlag::Fog, true);
        ctx.screen().set_show_flag(ShowFlag::Particles, true);

        // Characters.md
        let me = ctx.me();
        if let Some(mut pawn) = ctx.components().get_mut::<Pawn>(me) {
            pawn.jump = true;
        }
        if let Some(player) = ctx.world().player_pawn() {
            if let Some(mut controller) = ctx.components().get_mut::<PlayerController>(player) {
                controller.arm_length = 0.0;
            }
        }
    }
}

#[test]
fn the_manual_examples_work() {
    let mut app = test_app_with(60.0, |app: &mut App| {
        app.add_actor::<Example>();
    });
    spawn_object(app.world_mut(), &floor());
    let object = LevelObjectData::new("Example", Transform::from_xyz(0.0, 0.0, 0.0), ObjectKind::Mannequin)
        .with_actor(ActorData::new("Example"));
    let example = spawn_object(app.world_mut(), &object);
    run(&mut app, 0.5);

    let world = app.world_mut();
    let events = &world.get::<Example>(example).expect("the class runs").events;
    assert!(events.iter().any(|e| e == "scare"), "timers.after() called back: {events:?}");
    assert_eq!(world.get::<Example>(example).unwrap().flickers, 2, "timers.every() until cancelled");
    assert!(events.iter().any(|e| e == "floor"), "physics.cast_ray() found the floor: {events:?}");
    assert!(events.iter().any(|e| e == "move Stopped"), "nav.stop() ended the move: {events:?}");
    let overlaps: Vec<_> = events.iter().filter(|e| e.starts_with("overlap")).collect();
    assert_eq!(overlaps, ["overlap begin", "overlap end"], "the floor in its volume, until it was taken away");
    assert_eq!(world.get::<Character>(example).unwrap().walk_speed, 4.0, "components().get_mut changed it");
    let ghosts = world
        .query::<(&Name, Has<bevy::ecs::entity_disabling::Disabled>)>()
        .iter(world)
        .filter(|(n, _)| n.as_str() == "Ghost")
        .map(|(_, disabled)| disabled)
        .collect::<Vec<_>>();
    assert_eq!(ghosts, [true], "spawned, then destroyed");
}

/// The examples from Widget.md.
#[test]
fn the_widget_examples_work() {
    use nos_engine::widget::*;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), WidgetPlugin)).init_asset::<Image>();
    // No window here, so give the camera a picture to draw on.
    let size = bevy::render::render_resource::Extent3d { width: 640, height: 448, depth_or_array_layers: 1 };
    let picture = Image::new_fill(
        size,
        bevy::render::render_resource::TextureDimension::D2,
        &[0; 4],
        bevy::render::render_resource::TextureFormat::Bgra8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    );
    let picture = app.world_mut().resource_mut::<Assets<Image>>().add(picture);
    let target = bevy::render::camera::RenderTarget::Image(picture.into());
    app.world_mut().spawn(Camera { target, ..default() });

    // For Rust tools: a tree of one's own, drawn with ShownWidget.
    fn show_clock(mut commands: Commands, camera: Single<Entity, With<Camera>>) {
        let camera = *camera;
        let clock = Element::new("Clock", ElementKind::Text(TextLook::new("03:14:07")))
            .with_layout(Layout::at(Anchor::BottomLeft, [16.0, -16.0]));
        let root = Element::new("Root", ElementKind::Canvas).with_children([clock]);
        commands.spawn(ShownWidget { widget: Widget { design_height: 480.0, root }, camera });
    }
    app.world_mut().run_system_once(show_clock).unwrap();
    app.update();
    let mut parts = app.world_mut().query::<(Entity, &WidgetPart)>();
    let names: Vec<String> = parts.iter(app.world()).map(|(_, p)| p.name.clone()).collect();
    assert_eq!(names.len(), 2, "{names:?}");
    assert!(names.contains(&"Clock".to_owned()));
    let mut shown = app.world_mut().query_filtered::<Entity, With<ShownWidget>>();
    let shown = shown.single(app.world()).unwrap();

    // WidgetEvent: the keypad example.
    #[derive(Resource, Default)]
    struct Opened(bool);
    fn keypad(mut events: EventReader<WidgetEvent>, mut opened: ResMut<Opened>) {
        for event in events.read() {
            match (event.part.as_str(), &event.says) {
                ("Key1", WidgetSays::Clicked) => info!("1 pressed"),
                ("Code", WidgetSays::Committed(code, TextCommit::Enter)) if code == "1998" => opened.0 = true,
                _ => {}
            }
        }
    }
    app.init_resource::<Opened>().add_systems(Update, keypad);
    let says = WidgetSays::Committed("1998".into(), TextCommit::Enter);
    app.world_mut().send_event(WidgetEvent { widget: shown, part: "Code".into(), says, element: None });
    app.update();
    assert!(app.world().resource::<Opened>().0);

    // Taken away with its entity.
    app.world_mut().entity_mut(shown).despawn();
    app.update();
    assert_eq!(parts.iter(app.world()).count(), 0);
}

/// ActorContext.md, "widgets": the crosshair and prompt, a menu, a button.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
struct Crosshair {
    #[serde(skip)]
    prompt: Option<Entity>,
    #[serde(skip)]
    pressed: bool,
}

impl Actor for Crosshair {
    fn on_begin(&mut self, ctx: &mut ActorContext) {
        // ActorContext.md: widgets
        let root = ctx.widgets().create_on_screen(0);
        if let Some(crosshair) = ctx.widgets().add(root, WidgetType::Image, "Crosshair") {
            ctx.widgets().set_anchor(crosshair, Anchor::Centre);
            ctx.widgets().set_size(crosshair, 3.0, 3.0);
            ctx.widgets().set_colour(crosshair, Color::srgba(0.92, 0.92, 0.88, 0.6));
        }
        self.prompt = ctx.widgets().add(root, WidgetType::Text, "Prompt");
        if let Some(prompt) = self.prompt {
            ctx.widgets().set_anchor(prompt, Anchor::Centre);
            ctx.widgets().set_position(prompt, 0.0, 56.0);
            ctx.widgets().set_font(prompt, "", 22.0);
            ctx.widgets().set_shadow(prompt, 2.0, 2.0, Color::srgba(0.0, 0.0, 0.0, 0.8));
        }
        assert!(self.menu(ctx, root).is_some());

        // widgets.on_clicked
        let root = ctx.widgets().create_on_screen(1);
        if let Some(ok) = ctx.widgets().add(root, WidgetType::Button, "Ok") {
            ctx.widgets().on_clicked(ok, Self::pressed);
        }
    }

    fn on_tick(&mut self, ctx: &mut ActorContext, _dt: f32) {
        if let Some(prompt) = self.prompt {
            ctx.widgets().set_text(prompt, "[E] Open");
        }
    }
}

impl Crosshair {
    /// widgets.add
    fn menu(&mut self, ctx: &mut ActorContext, root: Entity) -> Option<Entity> {
        let menu = ctx.widgets().add(root, WidgetType::Column, "Menu")?;
        let ok = ctx.widgets().add(menu, WidgetType::Button, "Ok")?;
        let words = ctx.widgets().add(ok, WidgetType::Text, "OkWords")?;
        ctx.widgets().set_text(words, "OK");
        Some(menu)
    }

    /// widgets.on_clicked
    fn pressed(&mut self, ctx: &mut ActorContext, button: Entity) {
        ctx.widgets().remove(button);
        self.pressed = true;
    }
}

#[test]
fn the_widgets_from_code_examples_work() {
    use nos_engine::widget::{ElementKind, ElementOf, ScreenRoot, WidgetElement, WidgetEvent, WidgetPlugin, WidgetSays};
    let mut app = test_app_with(60.0, (WidgetPlugin, |app: &mut App| {
        app.add_actor::<Crosshair>();
    }));
    let data = LevelObjectData::new("Hands", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("Crosshair"));
    let hands = spawn_object(app.world_mut(), &data);
    run(&mut app, 0.1);
    let mut elements = app.world_mut().query::<(Entity, &WidgetElement, Option<&ElementOf>)>();
    let all: Vec<_> = elements.iter(app.world()).map(|(e, w, of)| (e, w.0.clone(), of.map(|o| o.0))).collect();
    let prompt = all.iter().find(|(_, w, _)| w.name == "Prompt").unwrap();
    assert!(matches!(&prompt.1.kind, ElementKind::Text(look) if look.text == "[E] Open" && look.size == 22.0));
    assert!(all.iter().any(|(_, w, _)| w.name == "OkWords"));

    // The button on the root of z order 1 removes itself when clicked.
    let on_top = |of: &Option<Entity>| of.is_some_and(|root| app.world().get::<ScreenRoot>(root).is_some_and(|r| r.z_order == 1));
    let (ok, ..) = all.iter().find(|(_, w, of)| w.name == "Ok" && on_top(of)).unwrap();
    let says = WidgetSays::Clicked;
    app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: "Ok".into(), says, element: Some(*ok) });
    run(&mut app, 0.05);
    assert!(app.world().get::<Crosshair>(hands).unwrap().pressed);
    assert!(app.world().get_entity(*ok).is_err());
}

/// ActorContext.md, widgets.create_on_panel, create_on_camera and aim_pointer:
/// a sign that fills its own panel, labels a camera's picture, and presses
/// panels with E.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
struct Sign {
    #[serde(skip)]
    pressing: bool,
}

impl Actor for Sign {
    fn on_begin(&mut self, ctx: &mut ActorContext) {
        assert!(self.label(ctx).is_some());

        // widgets.create_on_panel
        let me = ctx.me();
        let Some(root) = ctx.widgets().create_on_panel(me) else { return };
        if let Some(sign) = ctx.widgets().add(root, WidgetType::Text, "Sign") {
            ctx.widgets().set_anchor(sign, Anchor::Centre);
            ctx.widgets().set_text(sign, "EXIT");
        }
    }

    // widgets.aim_pointer
    fn on_tick(&mut self, ctx: &mut ActorContext, _dt: f32) {
        if self.pressing && !ctx.input().is_down(KeyCode::KeyE) {
            ctx.widgets().release_pointer();
            self.pressing = false;
        }
        let view = ctx.camera().view_point();
        let player = ctx.world().player_pawn();
        let ignore: Vec<Entity> = player.into_iter().collect();
        let end = view.translation + view.forward() * 2.5;
        if ctx.widgets().aim_pointer(view.translation, end, &ignore).is_some()
            && ctx.input().just_pressed(KeyCode::KeyE)
        {
            ctx.widgets().press_pointer();
            self.pressing = true;
        }
    }
}

impl Sign {
    /// widgets.create_on_camera
    fn label(&mut self, ctx: &mut ActorContext) -> Option<Entity> {
        let camera = ctx.world().find("Hall Camera")?;
        let root = ctx.widgets().create_on_camera(camera)?;
        let label = ctx.widgets().add(root, WidgetType::Text, "Label")?;
        ctx.widgets().set_text(label, "CAM 2");
        ctx.widgets().set_font(label, "", 40.0);
        Some(label)
    }
}

#[test]
fn the_panel_and_camera_widget_examples_work() {
    use nos_engine::{
        cctv::{CctvPlugin, SecurityCamera},
        widget::{CameraRoot, PanelRoot, PlacedWidget, ShownWidget, WidgetPanel, WidgetPlugin, WidgetPointer},
    };
    let mut app = test_app_with(60.0, (WidgetPlugin, CctvPlugin, |app: &mut App| {
        app.add_actor::<Sign>();
    }));
    let camera = LevelObjectData::new("Hall Camera", Transform::IDENTITY, ObjectKind::Camera(SecurityCamera::default()));
    spawn_object(app.world_mut(), &camera);
    // No player here: the view is at the origin looking along -Z, at the
    // middle of this 2 m panel 1.5 m away.
    let panel = ObjectKind::Panel(PlacedWidget { size: [2.0, 2.0], ..default() });
    let data = LevelObjectData::new("Sign", Transform::from_xyz(0.0, -1.0, -1.5), panel).with_actor(ActorData::new("Sign"));
    let sign = spawn_object(app.world_mut(), &data);
    run(&mut app, 0.1);
    let mut roots = app.world_mut().query::<(&ShownWidget, Has<PanelRoot>, Has<CameraRoot>)>();
    let roots: Vec<_> = roots.iter(app.world()).map(|(s, p, c)| (s.camera, p, c)).collect();
    let panel_camera = app.world().get::<Children>(sign).unwrap().iter().find(|c| app.world().get::<WidgetPanel>(*c).is_some()).unwrap();
    assert!(roots.contains(&(panel_camera, true, false)), "on the panel");
    assert!(roots.iter().any(|(_, p, c)| !p && *c), "over the camera's picture");
    assert_eq!(app.world().resource::<WidgetPointer>().camera, Some(panel_camera), "aimed at the panel");
}

use nos_engine::widget::TextCommit;

/// ActorContext.md, widgets.on_check_changed and the rest: an options menu, and
/// the looks and animations.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
struct OptionsMenu {
    subtitles: bool,
    volume: f32,
}

impl Actor for OptionsMenu {
    const TICKS: bool = false;

    fn on_begin(&mut self, ctx: &mut ActorContext) {
        // widgets.on_check_changed, on_value_changed, on_text_changed, on_text_committed
        let root = ctx.widgets().create_on_screen(1);
        let Some(menu) = ctx.widgets().add(root, WidgetType::Column, "Menu") else { return };
        if let Some(subtitles) = ctx.widgets().add(menu, WidgetType::CheckBox, "Subtitles") {
            ctx.widgets().set_checked(subtitles, true);
            ctx.widgets().on_check_changed(subtitles, Self::subtitles_changed);
        }
        if let Some(volume) = ctx.widgets().add(menu, WidgetType::Slider, "Volume") {
            ctx.widgets().set_range(volume, 0.0, 10.0, 1.0);
            ctx.widgets().set_value(volume, 7.0);
            ctx.widgets().on_value_changed(volume, Self::volume_changed);
        }
        if let Some(name) = ctx.widgets().add(menu, WidgetType::TextBox, "Name") {
            ctx.widgets().set_hint(name, "YOUR NAME");
            ctx.widgets().set_max_length(name, 10);
            ctx.widgets().on_text_committed(name, Self::name_sent);
        }
        self.looks(ctx, root);
    }
}

impl OptionsMenu {
    fn subtitles_changed(&mut self, _ctx: &mut ActorContext, _check_box: Entity, checked: bool) {
        self.subtitles = checked;
    }

    fn volume_changed(&mut self, _ctx: &mut ActorContext, _slider: Entity, value: f32) {
        self.volume = value;
    }

    fn name_sent(&mut self, ctx: &mut ActorContext, _text_box: Entity, text: &str, how: TextCommit) {
        if how == TextCommit::Enter {
            ctx.log().info(&format!("Hello, {text}"));
        }
    }

    fn looks(&mut self, ctx: &mut ActorContext, root: Entity) -> Option<()> {
        use nos_engine::widget::Ease;
        let clock = ctx.widgets().add(root, WidgetType::Text, "Clock")?;
        let frame = ctx.widgets().add(root, WidgetType::Box, "Frame")?;
        let key = ctx.widgets().add(root, WidgetType::Button, "Key")?;
        let rec_dot = ctx.widgets().add(root, WidgetType::Box, "RecDot")?;
        let notice = ctx.widgets().add(root, WidgetType::Box, "Notice")?;
        // widgets.set_outline
        ctx.widgets().set_outline(clock, 1.0, Color::BLACK);
        // widgets.set_edge, set_corners
        ctx.widgets().set_edge(frame, 2.0, Color::srgb(0.95, 0.95, 0.9));
        ctx.widgets().set_corners(frame, 4.0);
        // widgets.set_button_colours
        let (normal, hovered, pressed) = (Color::srgb(0.18, 0.2, 0.18), Color::srgb(0.3, 0.34, 0.3), Color::srgb(0.1, 0.1, 0.1));
        ctx.widgets().set_button_colours(key, normal, hovered, pressed);
        // widgets.play_blink, play_fade, play_move
        ctx.widgets().play_blink(rec_dot, 1.0, 0.6);
        ctx.widgets().play_fade(notice, 0.0, 1.0, 0.5, Ease::Out);
        ctx.widgets().play_move(notice, Vec2::new(0.0, -20.0), Vec2::ZERO, 0.5, Ease::Out);
        Some(())
    }
}

#[test]
fn the_control_and_animation_examples_work() {
    use nos_engine::widget::{ElementAnimations, ElementKind, WidgetElement, WidgetEvent, WidgetPlugin, WidgetSays, WidgetValue};
    let mut app = test_app_with(60.0, (WidgetPlugin, |app: &mut App| {
        app.add_actor::<OptionsMenu>();
    }));
    let data = LevelObjectData::new("Options", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("OptionsMenu"));
    let options = spawn_object(app.world_mut(), &data);
    app.update();
    let find = |app: &mut App, name: &str| {
        let mut elements = app.world_mut().query::<(Entity, &WidgetElement)>();
        elements.iter(app.world()).find(|(_, e)| e.0.name == name).map(|(e, w)| (e, w.0.clone())).unwrap()
    };
    let (volume, slider) = find(&mut app, "Volume");
    assert!(matches!(slider.kind, ElementKind::Slider(ref l) if l.value == 7.0 && l.max == 10.0));
    assert!(matches!(find(&mut app, "Frame").1.kind, ElementKind::Border { corners: 4.0, edge_width: 2.0, .. }));
    let (notice, _) = find(&mut app, "Notice");
    assert_eq!(app.world().get::<ElementAnimations>(notice).map(|a| a.changes().count()), Some(2), "a fade and a move");

    // The player moves the slider and unticks subtitles.
    let (subtitles, _) = find(&mut app, "Subtitles");
    for (element, says) in [(volume, WidgetValue::Number(3.0)), (subtitles, WidgetValue::Checked(false))] {
        let says = WidgetSays::Changed(says);
        app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: String::new(), says, element: Some(element) });
        app.update();
    }
    let menu = app.world().get::<OptionsMenu>(options).unwrap();
    assert_eq!((menu.volume, menu.subtitles), (3.0, false));

    // The fade and move end as they said, and stay.
    run(&mut app, 0.6);
    let (_, faded) = find(&mut app, "Notice");
    assert_eq!((faded.opacity, faded.translation), (1.0, [0.0, 0.0]));
    assert!(app.world().get::<ElementAnimations>(notice).is_none());
}

/// ActorContext.md, input.set_mode and set_mouse_cursor_visible: a pause menu
/// that takes the mouse and keys while it's open.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
struct PauseMenu {
    #[serde(skip)]
    menu: Option<Entity>,
}

impl Actor for PauseMenu {
    fn on_begin(&mut self, ctx: &mut ActorContext) {
        let root = ctx.widgets().create_on_screen(10);
        self.menu = ctx.widgets().add(root, WidgetType::Column, "Pause");
        let Some(menu) = self.menu else { return };
        ctx.widgets().set_visible(menu, false);
        if let Some(back) = ctx.widgets().add(menu, WidgetType::Button, "Back") {
            ctx.widgets().on_clicked(back, Self::close);
        }
    }

    fn on_tick(&mut self, ctx: &mut ActorContext, _dt: f32) {
        // Read only in the game's mode: Tab doesn't reach the game while the menu has the keys.
        if ctx.input().just_pressed(KeyCode::Tab) {
            self.open(ctx);
        }
    }
}

impl PauseMenu {
    // input.set_mode
    fn open(&mut self, ctx: &mut ActorContext) {
        let Some(menu) = self.menu else { return };
        ctx.widgets().set_visible(menu, true);
        ctx.input().set_mode(InputMode::Widgets);
        ctx.input().set_mouse_cursor_visible(true);
    }

    fn close(&mut self, ctx: &mut ActorContext, _back: Entity) {
        let Some(menu) = self.menu else { return };
        ctx.widgets().set_visible(menu, false);
        ctx.input().set_mouse_cursor_visible(false);
        ctx.input().set_mode(InputMode::Game);
    }
}

#[test]
fn the_input_mode_example_works() {
    use bevy::input::ButtonState;
    use nos_engine::{
        player::PlayerInput,
        testing::key,
        widget::{WidgetElement, WidgetEvent, WidgetPlugin, WidgetSays},
    };
    let mut app = test_app_with(60.0, (WidgetPlugin, |app: &mut App| {
        app.add_actor::<PauseMenu>();
    }));
    let data = LevelObjectData::new("Pause", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("PauseMenu"));
    spawn_object(app.world_mut(), &data);
    run(&mut app, 0.1);
    key(&mut app, KeyCode::Tab, ButtonState::Pressed);
    run(&mut app, 0.05);
    let input = *app.world().resource::<PlayerInput>();
    assert_eq!((input.mode, input.show_mouse_cursor), (InputMode::Widgets, true));

    let mut elements = app.world_mut().query::<(Entity, &WidgetElement)>();
    let back = elements.iter(app.world()).find(|(_, e)| e.0.name == "Back").unwrap().0;
    app.world_mut().send_event(WidgetEvent { widget: Entity::PLACEHOLDER, part: String::new(), says: WidgetSays::Clicked, element: Some(back) });
    run(&mut app, 0.05);
    assert_eq!(*app.world().resource::<PlayerInput>(), PlayerInput::default(), "the game's again");
}

/// ActorContext.md, input actions: bind_key and add_context, action_value and
/// action_started, keys_for_action.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
#[require(Character)]
struct UseAndMove {
    #[serde(skip)]
    used: u32,
    #[serde(skip)]
    prompt: String,
}

impl Actor for UseAndMove {
    fn on_begin(&mut self, ctx: &mut ActorContext) {
        ctx.input().bind_key("Game", "Use", KeyCode::KeyE, Vec3::X);
        ctx.input().bind_key("Game", "Move", KeyCode::KeyW, Vec3::NEG_Z);
        ctx.input().bind_key("Game", "Move", KeyCode::KeyS, Vec3::Z);
        ctx.input().add_context("Game", 0, true);
    }

    fn on_tick(&mut self, ctx: &mut ActorContext, _dt: f32) {
        if ctx.input().action_started("Use") {
            self.used += 1; // what Use does, once per press
        }
        let walk = ctx.input().action_value("Move");
        if walk != Vec3::ZERO {
            ctx.motion().add_input(walk, 1.0);
        }
        // input.keys_for_action
        let prompt = match ctx.input().keys_for_action("Use").first() {
            Some(key) => format!("[{}] Open", key.name()),
            None => "Open".to_string(),
        };
        self.prompt = prompt;
    }
}

/// Characters.md, the player's controls; ActorContext.md: motion.control_rotation,
/// add_yaw_input, add_pitch_input, camera.set_view_pitch_limits, movement.jump,
/// set_orient_to_movement, camera.set_arm_length; a mouse axis bound to "Look".
#[derive(Component, Serialize, Deserialize, ClassFields)]
#[serde(default)]
#[require(Character)]
struct PlayerControls {
    walk_speed: f32,
    run_speed: f32,
    arm_length: f32,
    look_sensitivity: f32,
    invert_look: bool,
    #[serde(skip)]
    third_person: bool,
}

impl Default for PlayerControls {
    fn default() -> Self {
        Self { walk_speed: 4.0, run_speed: 8.0, arm_length: 4.5, look_sensitivity: 0.0025, invert_look: false, third_person: false }
    }
}

impl Actor for PlayerControls {
    fn on_begin(&mut self, ctx: &mut ActorContext) {
        // The mouse's movement times the sensitivity; inverted, its y the other way.
        let up = if self.invert_look { -self.look_sensitivity } else { self.look_sensitivity };
        ctx.input().bind_key("Player", "Look", MouseAxis::XY, Vec3::new(self.look_sensitivity, up, 0.0));
        ctx.camera().set_view_pitch_limits(-1.45, 1.45);
        ctx.input().bind_key("Player", "Move", KeyCode::KeyW, Vec3::Y);
        ctx.input().bind_key("Player", "Move", KeyCode::KeyS, Vec3::NEG_Y);
        ctx.input().bind_key("Player", "Move", KeyCode::KeyD, Vec3::X);
        ctx.input().bind_key("Player", "Move", KeyCode::KeyA, Vec3::NEG_X);
        ctx.input().bind_key("Player", "Jump", KeyCode::Space, Vec3::X);
        ctx.input().bind_key("Player", "Run", KeyCode::ShiftLeft, Vec3::X);
        ctx.input().bind_key("Player", "View", KeyCode::KeyV, Vec3::X);
        ctx.input().add_context("Player", 0, true);
        ctx.movement().set_max_walk_speed(self.walk_speed);
        ctx.camera().set_arm_length(0.0);
        ctx.movement().set_orient_to_movement(false);
    }

    fn on_tick(&mut self, ctx: &mut ActorContext, _dt: f32) {
        // motion.add_yaw_input, add_pitch_input: the mouse turns the view.
        let turn = ctx.input().action_value("Look");
        ctx.motion().add_yaw_input(turn.x);
        ctx.motion().add_pitch_input(turn.y);
        // motion.control_rotation: walk the way the view faces, kept level.
        let wish = ctx.input().action_value("Move");
        let look = ctx.motion().control_rotation();
        let forward = (look * Vec3::NEG_Z).with_y(0.0).normalize_or_zero();
        let right = (look * Vec3::X).with_y(0.0).normalize_or_zero();
        ctx.motion().add_input(forward, wish.y);
        ctx.motion().add_input(right, wish.x);
        // movement.jump
        if ctx.input().action_started("Jump") {
            ctx.movement().jump();
        }
        // Running is walking faster.
        let speed = if ctx.input().is_action_down("Run") { self.run_speed } else { self.walk_speed };
        ctx.movement().set_max_walk_speed(speed);
        // camera.set_arm_length, movement.set_orient_to_movement
        if ctx.input().action_started("View") {
            self.third_person = !self.third_person;
            let arm = if self.third_person { self.arm_length } else { 0.0 };
            ctx.camera().set_arm_length(arm);
            ctx.movement().set_orient_to_movement(self.third_person);
        }
    }
}

#[test]
fn the_player_controls_example_works() {
    use bevy::input::ButtonState;
    use nos_engine::testing::key;
    let mut app = test_app_with(60.0, |app: &mut App| {
        app.add_actor::<PlayerControls>();
    });
    spawn_object(app.world_mut(), &floor());
    let data = LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player).with_actor(ActorData::new("PlayerControls"));
    let player = spawn_object(app.world_mut(), &data);
    run(&mut app, 0.3);
    let at = |app: &App| app.world().get::<Transform>(player).unwrap().translation;

    // The mouse right a hundred pixels and away: a quarter radian right and up.
    app.world_mut().send_event(bevy::input::mouse::MouseMotion { delta: Vec2::new(100.0, -100.0) });
    app.update();
    let pawn = app.world().get::<Pawn>(player).unwrap();
    assert!((pawn.yaw + 0.25).abs() < 1e-5 && (pawn.pitch - 0.25).abs() < 1e-5, "looked: {} {}", pawn.yaw, pawn.pitch);
    app.world_mut().get_mut::<Pawn>(player).unwrap().yaw = 0.0;

    key(&mut app, KeyCode::KeyW, ButtonState::Pressed);
    run(&mut app, 1.0);
    let walked = at(&app);
    assert!((walked.z + 4.0).abs() < 0.2 && walked.x.abs() < 0.01, "walked 4 m ahead: {walked}");
    key(&mut app, KeyCode::ShiftLeft, ButtonState::Pressed);
    run(&mut app, 0.5);
    assert!((at(&app).z - walked.z + 4.0).abs() < 0.3, "ran 4 m in half a second: {}", at(&app));
    key(&mut app, KeyCode::KeyW, ButtonState::Released);
    key(&mut app, KeyCode::ShiftLeft, ButtonState::Released);
    key(&mut app, KeyCode::Space, ButtonState::Pressed);
    run(&mut app, 0.2);
    assert!(at(&app).y > 0.5, "jumped: {}", at(&app));

    key(&mut app, KeyCode::KeyV, ButtonState::Pressed);
    run(&mut app, 0.05);
    assert_eq!(app.world().get::<PlayerController>(player).unwrap().arm_length, 4.5, "third person");
    assert!(app.world().get::<Character>(player).unwrap().face_movement);
}

#[test]
fn the_input_action_examples_work() {
    use bevy::input::ButtonState;
    use nos_engine::testing::key;
    let mut app = test_app_with(60.0, |app: &mut App| {
        app.add_actor::<UseAndMove>();
    });
    spawn_object(app.world_mut(), &floor());
    let data = LevelObjectData::new("Mover", Transform::IDENTITY, ObjectKind::Mannequin).with_actor(ActorData::new("UseAndMove"));
    let mover = spawn_object(app.world_mut(), &data);
    run(&mut app, 0.1);
    key(&mut app, KeyCode::KeyE, ButtonState::Pressed);
    key(&mut app, KeyCode::KeyW, ButtonState::Pressed);
    run(&mut app, 0.5);
    let me = app.world().get::<UseAndMove>(mover).unwrap();
    assert_eq!((me.used, me.prompt.as_str()), (1, "[E] Open"), "used once while held");
    let z = app.world().get::<Transform>(mover).unwrap().translation.z;
    assert!(z < -0.5, "walked along -Z: {z}");
}

/// ActorContext.md: light.add_spot_light, set_visible, is_visible,
/// set_cone_angle, set_intensity, and transform.set_attach_lag: a flashlight
/// on an object of its own, as a game would make one.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
struct Torch {
    narrow: bool,
}

impl Actor for Torch {
    fn on_begin(&mut self, ctx: &mut ActorContext) {
        ctx.input().bind_key("Torch", "Flashlight", KeyCode::KeyF, Vec3::X);
        ctx.input().add_context("Torch", 0, true);
        // light.add_spot_light: the game's flashlight, on its own object.
        let me = ctx.me();
        ctx.light().add_spot_light(me);
        ctx.light().set_cone_angle(me, 24.0);
        if let Some(arm) = ctx.camera().arm_object() {
            ctx.transform().attach(me, arm, Transform::from_xyz(0.2, -0.25, 0.0));
        }
        // transform.set_attach_lag, camera.arm_object: a beam that turns after the view.
        let torch = me;
        if let Some(arm) = ctx.camera().arm_object() {
            ctx.transform().attach(torch, arm, Transform::from_xyz(0.2, -0.25, 0.0));
            ctx.transform().set_attach_lag(torch, 0.0, 14.0);
        }
        // light.set_cone_angle: a narrower, brighter beam.
        if self.narrow {
            ctx.light().set_cone_angle(me, 15.0);
            ctx.light().set_intensity(me, 2.5);
        }
        // light.set_range: the flashlight reaches less as its batteries run down.
        let reach = ctx.light().range(me);
        ctx.light().set_range(me, (reach - 0.5).max(4.0));
        // light.set_intensity: a lamp at half strength while the power fails.
        if let Some(lamp) = ctx.world().find("Hall Lamp") {
            let full = ctx.light().intensity(lamp);
            ctx.light().set_intensity(lamp, full * 0.5);
        }
        // light.set_colour: the hall lamp goes red when the alarm starts.
        if let Some(lamp) = ctx.world().find("Hall Lamp") {
            ctx.light().set_colour(lamp, Color::srgb(1.0, 0.1, 0.05));
        }
    }

    fn on_tick(&mut self, ctx: &mut ActorContext, _dt: f32) {
        let me = ctx.me();
        // light.set_visible: F switches it.
        if ctx.input().action_started("Flashlight") {
            let on = !ctx.light().is_visible(me);
            ctx.light().set_visible(me, on);
        }
    }
}

#[test]
fn the_light_examples_work() {
    use bevy::input::ButtonState;
    use nos_engine::testing::{key, player_camera, stop};
    let mut app = test_app_with(60.0, |app: &mut App| {
        app.add_actor::<Torch>();
    });
    app.world_mut().spawn(player_camera());
    spawn_object(app.world_mut(), &floor());
    let player = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player));
    let lamp = ObjectKind::PointLight { color: [1.0; 3], intensity: 2.0, range: 5.0, mode: LightMobility::Dynamic, length: 0.0, shadows: false, fog_glow: 1.0, fades_evenly: false, fade_curve: nos_engine::render::FADE_CURVE, shine: 1.0, bounce: 1.0, bulb_size: 0.0, shadow_offset: nos_engine::render::SHADOW_OFFSET, shadow_offset_on_slopes: nos_engine::render::SHADOW_OFFSET_ON_SLOPES, shadows_in_fog: true, warmth: nos_engine::render::WHITE_WARMTH, colour_from_warmth: false, groups: Default::default() };
    let lamp = spawn_object(app.world_mut(), &LevelObjectData::new("Hall Lamp", Transform::from_xyz(0.0, 2.5, 0.0), lamp));
    let mut data = ActorData::new("Torch");
    data.set("narrow", "true").unwrap();
    let torch = spawn_object(app.world_mut(), &LevelObjectData::new("Torch", Transform::IDENTITY, ObjectKind::Empty).with_actor(data));
    run(&mut app, 0.2);
    let light = app.world().get::<NosSpotLight>(torch).expect("a spot light on its object").clone();
    assert_eq!((light.angle, light.intensity, light.range), (15.0, 2.5, 13.5));
    let arm = app.world().get::<ChildOf>(torch).map(ChildOf::parent).expect("attached");
    assert!(app.world().get::<PlayerViewArm>(arm).is_some(), "to the view's arm");
    let eyes = Vec3::Y * app.world().get::<Character>(player).unwrap().eye_height;
    let at = app.world().get::<GlobalTransform>(torch).unwrap().translation();
    assert!(at.abs_diff_eq(eyes + Vec3::new(0.2, -0.25, 0.0), 1e-4), "held low and right of the eyes: {at}");
    let hall = app.world().get::<NosPointLight>(lamp).unwrap();
    assert_eq!((hall.intensity, hall.color), (1.0, Color::srgb(1.0, 0.1, 0.05)), "half as bright, and red");

    key(&mut app, KeyCode::KeyF, ButtonState::Pressed);
    run(&mut app, 0.05);
    assert!(app.world().get::<LightHidden>(torch).is_some(), "F switched it off");
    key(&mut app, KeyCode::KeyF, ButtonState::Released);
    stop(&mut app);
    assert!(app.world().get::<NosSpotLight>(torch).is_none(), "gone after Stop");
}

/// ActorContext.md: input.set_mouse_captured (Esc and a click as the game's
/// own actions), input.keys_just_pressed and input.binding_value (rebinding the
/// key of "Move" that walks ahead to the next key pressed; Escape cancels).
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
#[require(Character)]
struct Rebinder {
    /// Waiting for the key to walk ahead with.
    listening: bool,
}

impl Actor for Rebinder {
    fn on_begin(&mut self, ctx: &mut ActorContext) {
        ctx.input().bind_key("Game", "Move", KeyCode::KeyW, Vec3::NEG_Z);
        ctx.input().bind_key("Game", "Move", KeyCode::KeyS, Vec3::Z);
        // input.set_mouse_captured: Esc frees the mouse, a click takes it back.
        ctx.input().bind_key("Game", "FreeMouse", KeyCode::Escape, Vec3::X);
        ctx.input().bind_key("Game", "TakeMouse", MouseButton::Left, Vec3::X);
        ctx.input().add_context("Game", 0, true);
    }

    fn on_tick(&mut self, ctx: &mut ActorContext, _dt: f32) {
        if self.listening {
            // input.keys_just_pressed: the next key pressed walks ahead.
            let pressed = ctx.input().keys_just_pressed();
            if let Some(&new) = pressed.first() {
                self.listening = false;
                if new != KeyCode::Escape.into() {
                    // input.binding_value: the key of Move that gives "ahead".
                    let keys = ctx.input().keys_for_action("Move");
                    for old in keys {
                        if ctx.input().binding_value("Game", "Move", old) == Some(Vec3::NEG_Z) {
                            ctx.input().unbind_key("Game", "Move", old);
                        }
                    }
                    ctx.input().bind_key("Game", "Move", new, Vec3::NEG_Z);
                }
            }
            return;
        }
        if ctx.input().action_started("FreeMouse") {
            ctx.input().set_mouse_captured(false);
        }
        if ctx.input().action_started("TakeMouse") {
            ctx.input().set_mouse_captured(true);
        }
        let walk = ctx.input().action_value("Move");
        if walk != Vec3::ZERO {
            ctx.motion().add_input(walk, 1.0);
        }
    }
}

#[test]
fn the_mouse_and_rebinding_examples_work() {
    use bevy::{input::ButtonState, window::PrimaryWindow};
    use bevy::input::mouse::MouseButtonInput;
    use nos_engine::testing::key;
    let mut app = test_app_with(60.0, |app: &mut App| {
        app.add_actor::<Rebinder>();
    });
    let window = app.world_mut().spawn((Window::default(), PrimaryWindow)).id();
    spawn_object(app.world_mut(), &floor());
    let mut data = ActorData::new("Rebinder");
    data.set("listening", "true").unwrap();
    let me = spawn_object(app.world_mut(), &LevelObjectData::new("Me", Transform::IDENTITY, ObjectKind::Mannequin).with_actor(data));
    run(&mut app, 0.1);
    let z = |app: &App| app.world().get::<Transform>(me).unwrap().translation.z;

    // Up arrow, pressed while listening, walks ahead instead of W.
    key(&mut app, KeyCode::ArrowUp, ButtonState::Pressed);
    run(&mut app, 0.05);
    assert!(!app.world().get::<Rebinder>(me).unwrap().listening);
    key(&mut app, KeyCode::ArrowUp, ButtonState::Released);
    run(&mut app, 0.05);
    key(&mut app, KeyCode::KeyW, ButtonState::Pressed);
    run(&mut app, 0.3);
    key(&mut app, KeyCode::KeyW, ButtonState::Released);
    run(&mut app, 0.05);
    assert!(z(&app).abs() < 0.01, "W does nothing now: {}", z(&app));
    key(&mut app, KeyCode::ArrowUp, ButtonState::Pressed);
    run(&mut app, 0.5);
    key(&mut app, KeyCode::ArrowUp, ButtonState::Released);
    assert!(z(&app) < -0.5, "Up walks ahead: {}", z(&app));

    // Esc frees the mouse, a click takes it back.
    let grabbed = |app: &App| app.world().get::<Window>(window).unwrap().cursor_options.grab_mode != bevy::window::CursorGrabMode::None;
    assert!(grabbed(&app));
    key(&mut app, KeyCode::Escape, ButtonState::Pressed);
    run(&mut app, 0.05);
    key(&mut app, KeyCode::Escape, ButtonState::Released);
    assert!(!grabbed(&app), "freed");
    app.world_mut().send_event(MouseButtonInput { button: MouseButton::Left, state: ButtonState::Pressed, window });
    run(&mut app, 0.05);
    assert!(grabbed(&app), "taken back");
}

/// ActorContext.md: widgets.is_hovered (a click outside the menu closes it).
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
struct ClickAway {
    #[serde(skip)]
    menu: Option<Entity>,
}

impl Actor for ClickAway {
    fn on_begin(&mut self, ctx: &mut ActorContext) {
        let root = ctx.widgets().create_on_screen(0);
        self.menu = ctx.widgets().add(root, WidgetType::Box, "Menu");
        ctx.input().set_mode(InputMode::Widgets);
    }

    fn on_tick(&mut self, ctx: &mut ActorContext, _dt: f32) {
        let Some(menu) = self.menu else { return };
        // widgets.is_hovered
        if ctx.input().keys_just_pressed().first() == Some(&MouseButton::Left.into())
            && !ctx.widgets().is_hovered(menu)
        {
            ctx.widgets().set_visible(menu, false);
        }
    }
}

#[test]
fn the_is_hovered_example_works() {
    use bevy::input::{mouse::MouseButtonInput, ButtonState};
    use nos_engine::widget::WidgetElement;
    let mut app = test_app_with(60.0, |app: &mut App| {
        app.add_actor::<ClickAway>();
    });
    let window = app.world_mut().spawn((Window::default(), bevy::window::PrimaryWindow)).id();
    let me = spawn_object(app.world_mut(), &LevelObjectData::new("Me", Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new("ClickAway")));
    run(&mut app, 0.1);
    let menu = app.world().get::<ClickAway>(me).unwrap().menu.unwrap();
    let shown = |app: &App| app.world().get::<WidgetElement>(menu).unwrap().0.visible;
    assert!(shown(&app));
    // The mouse on no picture: not over the menu, so the click closes it.
    app.world_mut().send_event(MouseButtonInput { button: MouseButton::Left, state: ButtonState::Pressed, window });
    run(&mut app, 0.05);
    assert!(!shown(&app));
}

/// Actor.md: Fields, Arrays.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
pub struct Siren {
    /// Seconds between wails, one after the other.
    delays: Vec<f32>,
    wail_sounds: Vec<String>,
}

impl Actor for Siren {
    fn fields(f: &mut Fields) {
        f.field("delays").units(Unit::Seconds).clamp_min(0.0);
        f.field("wail_sounds").asset(AssetKind::Sound);
    }
}

#[test]
fn the_array_field_example_works() {
    use nos_engine::actor::FieldKind;
    let mut app = test_app_with(60.0, |app: &mut App| {
        app.add_actor::<Siren>();
    });
    let siren = &app.world().resource::<ActorRegistry>().0["Siren"];
    let kinds: Vec<_> = siren.arrays.iter().map(|(name, kind)| (name.as_str(), *kind)).collect();
    assert_eq!(kinds, [("delays", FieldKind::Float), ("wail_sounds", FieldKind::Text)], "known while empty");
    let mut actor = ActorData::new("Siren");
    actor.set("delays", "[0.5, 2.0]").unwrap();
    actor.set("wail_sounds", r#"["Sounds/a.ogg", ""]"#).unwrap();
    let object = LevelObjectData::new("Siren", Transform::IDENTITY, ObjectKind::Empty).with_actor(actor);
    let siren = spawn_object(app.world_mut(), &object);
    run(&mut app, 0.1);
    let siren = app.world().get::<Siren>(siren).expect("the class runs");
    assert_eq!((siren.delays.as_slice(), siren.wail_sounds.len()), ([0.5, 2.0].as_slice(), 2), "empty ones kept");
}

/// Actor.md: Fields, Field settings.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
pub struct Beacon {
    /// On as play starts.
    lit: bool,
    /// How far it lights.
    range: f32,
    hum_sound: String,
}

impl Actor for Beacon {
    fn fields(f: &mut Fields) {
        f.field("range").units(Unit::Metres).clamp_min(0.0).clamp_max(20.0).edit_condition("lit");
        f.field("hum_sound").tooltip("Played while it's lit.").display_name("Hum").asset(AssetKind::Sound);
    }
}

#[test]
fn the_field_settings_example_works() {
    let app = test_app_with(60.0, |app: &mut App| {
        app.add_actor::<Beacon>();
        app.add_actor::<Siren>();
    });
    let registry = app.world().resource::<ActorRegistry>();
    let beacon = &registry.0["Beacon"];
    let range = beacon.info("range");
    assert_eq!((range.tooltip.as_str(), range.units, range.range()), ("How far it lights.", Some(Unit::Metres), 0.0..=20.0));
    assert_eq!(beacon.info("hum_sound").asset, Some(AssetKind::Sound));
    // The comments are the tooltips (ClassFields), the name shown as said.
    assert_eq!(beacon.info("lit").tooltip, "On as play starts.");
    assert_eq!((beacon.display_name("hum_sound"), beacon.display_name("lit")), ("Hum".into(), "Lit".into()));
    let mut lit = ActorData::new("Beacon");
    assert!(!beacon.can_edit("range", &lit), "greyed out while lit is off");
    lit.set("lit", "true").unwrap();
    assert!(beacon.can_edit("range", &lit));
    // Siren (Arrays): its elements' unit and asset kind.
    let siren = &registry.0["Siren"];
    assert_eq!(siren.info("delays").units, Some(Unit::Seconds));
    assert_eq!(siren.info("wail_sounds").asset, Some(AssetKind::Sound));
    assert_eq!(siren.info("delays").tooltip, "Seconds between wails, one after the other.");
    assert_eq!(siren.display_name("wail_sounds"), "Wail Sounds");
}

/// Actor.md: Fields, Objects. A door that writes down what it was told.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
pub struct Door {
    #[serde(skip)]
    told: Vec<String>,
}

impl Actor for Door {
    fn on_event(&mut self, _ctx: &mut ActorContext, event: &str, _from: Entity) {
        self.told.push(event.to_owned());
    }
}

/// A lamp, told too.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
pub struct Bulb {
    #[serde(skip)]
    told: Vec<String>,
}

impl Actor for Bulb {
    fn on_event(&mut self, _ctx: &mut ActorContext, event: &str, _from: Entity) {
        self.told.push(event.to_owned());
    }
}

#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
pub struct Lever {
    /// What pulling it opens: only a Door.
    door: ObjectRef<Door>,
    /// And what it lights up.
    lamps: Vec<ObjectRef>,
}

impl Actor for Lever {
    fn on_event(&mut self, ctx: &mut ActorContext, event: &str, _from: Entity) {
        if event == "pull" {
            if let Some(door) = self.door.get() {
                ctx.events().send(door, "open");
            }
            for lamp in self.lamps.iter().filter_map(ObjectRef::get) {
                ctx.events().send(lamp, "on");
            }
        }
    }
}

/// Pulls its lever as it begins.
#[derive(Component, Default, Serialize, Deserialize, ClassFields)]
#[serde(default)]
pub struct Puller {
    lever: ObjectRef<Lever>,
}

impl Actor for Puller {
    fn on_begin(&mut self, ctx: &mut ActorContext) {
        if let Some(lever) = self.lever.get() {
            ctx.events().send(lever, "pull");
        }
    }
}

#[test]
fn the_object_field_example_works() {
    let mut app = test_app_with(60.0, |app: &mut App| {
        app.add_actor::<Door>().add_actor::<Bulb>().add_actor::<Lever>().add_actor::<Puller>();
    });
    let class = &app.world().resource::<ActorRegistry>().0["Lever"];
    assert_eq!(class.objects.get("door").map(String::as_str), Some("Door"), "only a Door");
    assert_eq!(class.objects.get("lamps").map(String::as_str), Some(""), "any object");
    let object = |name: &str, class: &str| LevelObjectData::new(name, Transform::IDENTITY, ObjectKind::Empty).with_actor(ActorData::new(class));
    let mut lever = ActorData::new("Lever");
    lever.set("door", r#""Cellar Door""#).unwrap();
    lever.set("lamps", r#"["Hall Lamp", "Gone"]"#).unwrap();
    let lever = LevelObjectData::new("Lever", Transform::IDENTITY, ObjectKind::Empty).with_actor(lever);
    let door = spawn_object(app.world_mut(), &object("Cellar Door", "Door"));
    let lamp = spawn_object(app.world_mut(), &object("Hall Lamp", "Bulb"));
    let lever = spawn_object(app.world_mut(), &lever);
    let mut puller = ActorData::new("Puller");
    puller.set("lever", r#""Lever""#).unwrap();
    spawn_object(app.world_mut(), &LevelObjectData::new("Hand", Transform::IDENTITY, ObjectKind::Empty).with_actor(puller));
    run(&mut app, 0.2);
    let found = app.world().get::<Lever>(lever).unwrap();
    assert_eq!((found.door.get(), found.door.name()), (Some(door), "Cellar Door"));
    assert_eq!(found.lamps.iter().map(ObjectRef::get).collect::<Vec<_>>(), [Some(lamp), None], "a missing one is none");
    assert_eq!(app.world().get::<Door>(door).unwrap().told, ["open"]);
    assert_eq!(app.world().get::<Bulb>(lamp).unwrap().told, ["on"]);
}
