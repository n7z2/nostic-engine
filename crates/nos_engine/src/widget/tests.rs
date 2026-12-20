use bevy::{
    asset::RenderAssetUsages,
    input::{keyboard::{Key, KeyboardInput}, ButtonState},
    render::{
        camera::RenderTarget,
        render_resource::{Extent3d, TextureDimension, TextureFormat},
    },
};

use super::{build::ProgressFill, *};

fn sample() -> Widget {
    let text = |name: &str, words: &str| Element::new(name, ElementKind::Text(TextLook::new(words)));
    let corner = Element::new("Corner", ElementKind::HorizontalBox { gap: 4.0 })
        .with_layout(Layout::at(Anchor::BottomRight, [-10.0, -10.0]))
        .with_children([
            Element::new("Dot", ElementKind::Border { background: [1.0, 0.0, 0.0, 1.0], edge: [1.0; 4], edge_width: 0.0, corners: 8.0 })
                .with_layout(Layout::sized(16.0, 16.0)),
            text("Rec", "REC"),
        ]);
    let bar = Element::new("Battery", ElementKind::ProgressBar { value: 0.25, fill: [1.0; 4], background: [0.0; 4] })
        .with_layout(Layout::sized(40.0, 10.0));
    let root = Element::new("Root", ElementKind::Canvas)
        .with_children([corner, bar, text("Label", "CAM 1").with_layout(Layout::at(Anchor::TopLeft, [10.0, 10.0]))]);
    Widget { design_height: 480.0, root }
}

/// An app that runs widgets without a graphics card, and a camera drawing a
/// picture `height` lines high.
fn app(height: u32) -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), WidgetPlugin)).init_asset::<Image>();
    let size = Extent3d { width: height * 4 / 3, height, depth_or_array_layers: 1 };
    let picture = Image::new_fill(size, TextureDimension::D2, &[0; 4], TextureFormat::Bgra8UnormSrgb, RenderAssetUsages::default());
    let picture = app.world_mut().resource_mut::<Assets<Image>>().add(picture);
    let camera = app.world_mut().spawn(Camera { target: RenderTarget::Image(picture.into()), ..default() }).id();
    (app, camera)
}

fn part(app: &mut App, name: &str) -> Entity {
    let mut parts = app.world_mut().query::<(Entity, &WidgetPart)>();
    parts.iter(app.world()).find(|(_, p)| p.name == name).map(|(e, _)| e).unwrap_or_else(|| panic!("no part {name}"))
}

#[test]
fn elements_start_shown_and_solid() {
    let widget = Widget::default();
    assert_eq!(widget.design_height, 480.0);
    let text = Element::new("Hi", ElementKind::Text(TextLook::new("Hi")));
    assert!(text.visible);
    assert_eq!((text.opacity, text.translation), (1.0, [0.0; 2]));
    assert_eq!(widget.scale(1080), 2.25);
}

#[test]
fn a_shown_widget_is_built_and_goes() {
    let (mut app, camera) = app(480);
    let widget = sample();
    let shown = app.world_mut().spawn(ShownWidget { widget: widget.clone(), camera }).id();
    app.update();
    let mut parts = app.world_mut().query::<&WidgetPart>();
    assert_eq!(parts.iter(app.world()).count(), widget.root.count());
    let root = app.world().get::<WidgetRoot>(shown).copied();
    assert_eq!(root, Some(WidgetRoot { camera, height: 480 }));
    assert!(app.world().get::<UiTargetCamera>(shown).is_some());

    app.update();
    assert_eq!(parts.iter(app.world()).count(), widget.root.count(), "built once");

    app.world_mut().entity_mut(shown).despawn();
    app.update();
    let mut nodes = app.world_mut().query::<&Node>();
    assert_eq!(nodes.iter(app.world()).count(), 0);
}

#[test]
fn anchors_place_from_the_canvas_sides() {
    let (mut app, camera) = app(480);
    app.world_mut().spawn(ShownWidget { widget: sample(), camera });
    app.update();
    let corner = part(&mut app, "Corner");
    let slot = app.world().get::<ChildOf>(corner).unwrap().parent();
    let node = app.world().get::<Node>(slot).unwrap();
    assert_eq!((node.right, node.bottom), (Val::Px(10.0), Val::Px(10.0)));
    assert_eq!((node.justify_content, node.align_items), (JustifyContent::FlexEnd, AlignItems::FlexEnd));
    // The root fills the picture.
    let root = part(&mut app, "Root");
    let root = app.world().get::<Node>(root).unwrap();
    assert_eq!((root.width, root.height), (Val::Percent(100.0), Val::Percent(100.0)));
}

#[test]
fn sizes_follow_the_pictures_height() {
    let font_size = |height: u32| {
        let (mut app, camera) = app(height);
        app.world_mut().spawn(ShownWidget { widget: sample(), camera });
        app.update();
        let label = part(&mut app, "Label");
        let dot = part(&mut app, "Dot");
        let dot = app.world().get::<Node>(dot).unwrap().width;
        (app.world().get::<TextFont>(label).unwrap().font_size, dot)
    };
    assert_eq!(font_size(480), (16.0, Val::Px(16.0)));
    let (small, dot) = font_size(144);
    assert!((small - 16.0 * 0.3).abs() < 1e-4, "{small}");
    assert_eq!(dot, Val::Px(16.0 * 0.3));
}

#[test]
fn the_widget_is_built_again_when_it_changes() {
    let (mut app, camera) = app(480);
    let shown = app.world_mut().spawn(ShownWidget { widget: sample(), camera }).id();
    app.update();
    app.world_mut().get_mut::<ShownWidget>(shown).unwrap().widget.root.children.clear();
    app.update();
    let mut parts = app.world_mut().query::<&WidgetPart>();
    assert_eq!(parts.iter(app.world()).count(), 1);
}

#[test]
fn progress_bars_fill_part_way() {
    let fill_of = |value: f32| {
        let root = Element::new("Bar", ElementKind::ProgressBar { value, fill: [1.0; 4], background: [0.0; 4] });
        let (mut app, camera) = app(480);
        app.world_mut().spawn(ShownWidget { widget: Widget { root, ..default() }, camera });
        app.update();
        let mut fills = app.world_mut().query_filtered::<&Node, With<ProgressFill>>();
        fills.single(app.world()).unwrap().width
    };
    assert_eq!(fill_of(0.25), Val::Percent(25.0));
    assert_eq!(fill_of(1.5), Val::Percent(100.0));
    assert_eq!(fill_of(-1.0), Val::Percent(0.0));
}

#[test]
fn outlined_text_has_copies_behind() {
    let look = TextLook { outline: Some([0.0, 0.0, 0.0, 1.0]), ..TextLook::new("REC") };
    let root = Element::new("Rec", ElementKind::Text(look));
    let (mut app, camera) = app(480);
    app.world_mut().spawn(ShownWidget { widget: Widget { root, ..default() }, camera });
    app.update();
    let mut outlines = app.world_mut().query_filtered::<&Text, With<Outline>>();
    assert_eq!(outlines.iter(app.world()).count(), 8);
    let mut texts = app.world_mut().query::<&Text>();
    assert_eq!(texts.iter(app.world()).count(), 9);
}

#[test]
fn a_texts_lines_are_placed_in_its_box() {
    for (align, justify) in [
        (Align::Start, JustifyText::Left),
        (Align::Centre, JustifyText::Center),
        (Align::End, JustifyText::Right),
        (Align::Fill, JustifyText::Justified),
    ] {
        for outline in [None, Some([0.0, 0.0, 0.0, 1.0])] {
            let look = TextLook { outline, align, ..TextLook::new("DO NOT WATCH") };
            let root = Element::new("Words", ElementKind::Text(look)).with_layout(Layout::sized(60.0, 40.0));
            let (mut app, camera) = app(480);
            app.world_mut().spawn(ShownWidget { widget: Widget { root, ..default() }, camera });
            app.update();
            let mut texts = app.world_mut().query::<(&TextLayout, &Node)>();
            let texts: Vec<_> = texts.iter(app.world()).collect();
            assert_eq!(texts.len(), if outline.is_some() { 9 } else { 1 });
            for (text, node) in texts {
                assert_eq!(text.justify, justify);
                // Outlined, the copies fill the box, or there'd be nothing to centre them in.
                let fills = node.justify_self == JustifySelf::Stretch;
                assert!(outline.is_none() || fills == (align != Align::Start), "{align:?}: {:?}", node.justify_self);
            }
        }
    }
}

// --- Part 2: grid, scroll box and controls ---

fn controls() -> Widget {
    let root = Element::new("Root", ElementKind::Canvas).with_children([
        Element::new("Ok", ElementKind::Button(ButtonLook::default()))
            .with_children([Element::new("OkText", ElementKind::Text(TextLook::new("OK")))]),
        Element::new("Sound", ElementKind::CheckBox(CheckBoxLook::default())),
        Element::new("Volume", ElementKind::Slider(SliderLook { step: 0.25, ..default() })),
        Element::new("Code", ElementKind::TextBox(TextBoxLook { hint: "Code".into(), max_length: 3, ..default() })),
        Element::new("List", ElementKind::ScrollBox { gap: 2.0 }).with_children([Element::new("Item", ElementKind::Spacer)]),
        Element::new("Keys", ElementKind::Grid { columns: 3, gap: [2.0, 2.0] }),
    ]);
    Widget { root, ..default() }
}

/// Where layout would have put a part, and that it shows, as Bevy's layout and
/// visibility aren't run here.
fn lay_out(app: &mut App, name: &str, centre: Vec2, size: Vec2, stack_index: u32) {
    let entity = part(app, name);
    let mut world = app.world_mut().entity_mut(entity);
    let at = GlobalTransform::from_translation(centre.extend(0.0));
    world.insert((ComputedNode { size, stack_index, ..ComputedNode::DEFAULT }, at, InheritedVisibility::VISIBLE));
}

fn shown_controls() -> (App, Entity, Entity) {
    let (mut app, camera) = app(480);
    let shown = app.world_mut().spawn(ShownWidget { widget: controls(), camera }).id();
    app.update();
    lay_out(&mut app, "Ok", Vec2::new(50.0, 50.0), Vec2::new(40.0, 20.0), 5);
    lay_out(&mut app, "Sound", Vec2::new(50.0, 100.0), Vec2::new(16.0, 16.0), 5);
    lay_out(&mut app, "Volume", Vec2::new(150.0, 150.0), Vec2::new(100.0, 12.0), 5);
    lay_out(&mut app, "Code", Vec2::new(150.0, 200.0), Vec2::new(120.0, 20.0), 5);
    lay_out(&mut app, "List", Vec2::new(300.0, 300.0), Vec2::new(100.0, 100.0), 5);
    (app, camera, shown)
}

/// Moves the mouse to `at` with the button down or up for a frame; gives the
/// widget events of that frame.
fn mouse(app: &mut App, camera: Entity, at: Vec2, held: bool) -> Vec<WidgetEvent> {
    let was = app.world().resource::<WidgetPointer>().held;
    *app.world_mut().resource_mut::<WidgetPointer>() =
        WidgetPointer { camera: Some(camera), position: Some(at), held, pressed: held && !was, released: !held && was, scroll: 0.0 };
    app.update();
    app.world_mut().resource_mut::<Events<WidgetEvent>>().drain().collect()
}

fn click(app: &mut App, camera: Entity, at: Vec2) -> Vec<WidgetEvent> {
    let mut events = mouse(app, camera, at, true);
    events.extend(mouse(app, camera, at, false));
    events
}

fn says(events: &[WidgetEvent]) -> Vec<(String, WidgetSays)> {
    events.iter().map(|e| (e.part.clone(), e.says.clone())).collect()
}

#[test]
fn sliders_snap_to_their_steps() {
    let look = SliderLook { max: 10.0, step: 1.0, ..default() };
    assert_eq!((look.min, look.max, look.handle_width), (0.0, 10.0, 6.0));
    assert_eq!(look.snap(3.4), 3.0);
    assert_eq!(look.snap(12.0), 10.0);
}

#[test]
fn grids_and_scroll_boxes_lay_out() {
    let (mut app, _, _) = shown_controls();
    let keys = part(&mut app, "Keys");
    let node = app.world().get::<Node>(keys).unwrap();
    assert_eq!(node.display, Display::Grid);
    assert_eq!(node.grid_template_columns, vec![RepeatedGridTrack::fr(3, 1.0)]);
    let list = part(&mut app, "List");
    assert_eq!(app.world().get::<Node>(list).unwrap().overflow, Overflow::scroll_y());
}

#[test]
fn buttons_are_clicked() {
    let (mut app, camera, shown) = shown_controls();
    let ok = Vec2::new(50.0, 50.0);
    let events = click(&mut app, camera, ok);
    assert_eq!(events, [WidgetEvent { widget: shown, part: "Ok".into(), says: WidgetSays::Clicked, element: None }]);

    // Let go somewhere else: not a click.
    mouse(&mut app, camera, ok, true);
    assert!(mouse(&mut app, camera, Vec2::new(400.0, 10.0), false).is_empty());
    // Another camera's picture: nothing there.
    let other = app.world_mut().spawn(Camera::default()).id();
    assert!(click(&mut app, other, ok).is_empty());
}

/// The button let go of while the editor holds the game: not a click, and not
/// drawn pressed once the game goes on.
#[test]
fn a_button_let_go_of_while_the_game_is_held_comes_up() {
    use crate::{pause::{set_held, PausePlugin}, EngineMode};
    let (mut app, camera, _) = shown_controls();
    app.add_plugins((bevy::state::app::StatesPlugin, PausePlugin)).insert_state(EngineMode::Playing);
    let (ok, at) = (part(&mut app, "Ok"), Vec2::new(50.0, 50.0));
    let colour_now = |app: &App| app.world().get::<BackgroundColor>(ok).unwrap().0;
    let look = ButtonLook::default();
    mouse(&mut app, camera, at, true);
    set_held(app.world_mut(), true);
    assert!(mouse(&mut app, camera, at, true).is_empty());
    assert!(mouse(&mut app, camera, at, false).is_empty());
    assert_eq!(colour_now(&app), super::colour(look.pressed), "as it was while held");
    set_held(app.world_mut(), false);
    assert!(mouse(&mut app, camera, at, false).is_empty(), "no click");
    assert_eq!(colour_now(&app), super::colour(look.hovered));
    assert_eq!(click(&mut app, camera, at).len(), 1, "the next one is");
}

/// Changed while the button is down on it, a widget's nodes are new ones: still pressed,
/// still dragged.
#[test]
fn a_control_stays_held_while_its_widget_is_drawn_again() {
    let (mut app, camera, shown) = shown_controls();
    let draw_again = |app: &mut App| {
        app.world_mut().get_mut::<ShownWidget>(shown).unwrap().set_changed();
        app.update();
        lay_out(app, "Ok", Vec2::new(50.0, 50.0), Vec2::new(40.0, 20.0), 5);
        lay_out(app, "Volume", Vec2::new(150.0, 150.0), Vec2::new(100.0, 12.0), 5);
    };
    let first = part(&mut app, "Ok");
    mouse(&mut app, camera, Vec2::new(50.0, 50.0), true);
    draw_again(&mut app);
    let again = part(&mut app, "Ok");
    assert_ne!(again, first);
    assert_eq!(app.world().get::<BackgroundColor>(again).unwrap().0, super::colour(ButtonLook::default().pressed), "looks it at once");
    let let_go = mouse(&mut app, camera, Vec2::new(50.0, 50.0), false);
    assert_eq!(says(&let_go), [("Ok".into(), WidgetSays::Clicked)]);
    draw_again(&mut app);
    assert!(mouse(&mut app, camera, Vec2::new(50.0, 50.0), false).is_empty(), "once");

    mouse(&mut app, camera, Vec2::new(110.0, 150.0), true);
    draw_again(&mut app);
    let dragged = mouse(&mut app, camera, Vec2::new(190.0, 150.0), true);
    assert!(matches!(dragged.as_slice(), [WidgetEvent { says: WidgetSays::Changed(WidgetValue::Number(_)), .. }]), "{dragged:?}");
}

#[test]
fn buttons_light_up_under_the_mouse() {
    let (mut app, camera, _) = shown_controls();
    let ok = part(&mut app, "Ok");
    let colour_now = |app: &App| app.world().get::<BackgroundColor>(ok).unwrap().0;
    let look = ButtonLook::default();
    mouse(&mut app, camera, Vec2::new(50.0, 50.0), false);
    assert_eq!(colour_now(&app), super::colour(look.hovered));
    mouse(&mut app, camera, Vec2::new(50.0, 50.0), true);
    assert_eq!(colour_now(&app), super::colour(look.pressed));
    mouse(&mut app, camera, Vec2::new(400.0, 10.0), false);
    assert_eq!(colour_now(&app), super::colour(look.normal));
}

#[test]
fn check_boxes_tick() {
    let (mut app, camera, _) = shown_controls();
    let events = click(&mut app, camera, Vec2::new(50.0, 100.0));
    assert_eq!(says(&events), [("Sound".into(), WidgetSays::Changed(WidgetValue::Checked(true)))]);
    let sound = part(&mut app, "Sound");
    assert_eq!(app.world().get::<WidgetValue>(sound), Some(&WidgetValue::Checked(true)));
    let mark = app.world().get::<Children>(sound).unwrap()[0];
    assert_eq!(app.world().get::<BackgroundColor>(mark).unwrap().0.alpha(), 1.0, "the mark shows");
    click(&mut app, camera, Vec2::new(50.0, 100.0));
    assert_eq!(app.world().get::<BackgroundColor>(mark).unwrap().0.alpha(), 0.0);
}

#[test]
fn sliders_follow_the_mouse_in_steps() {
    let (mut app, camera, _) = shown_controls();
    // The bar goes from x = 100 to 200.
    let events = mouse(&mut app, camera, Vec2::new(172.0, 150.0), true);
    assert_eq!(says(&events), [("Volume".into(), WidgetSays::Changed(WidgetValue::Number(0.75)))]);
    // Held, it follows the mouse off the bar too.
    let events = mouse(&mut app, camera, Vec2::new(90.0, 300.0), true);
    assert_eq!(says(&events), [("Volume".into(), WidgetSays::Changed(WidgetValue::Number(0.0)))]);
    mouse(&mut app, camera, Vec2::new(200.0, 150.0), false);
    assert!(mouse(&mut app, camera, Vec2::new(150.0, 150.0), false).is_empty(), "let go: stays");
    let volume = part(&mut app, "Volume");
    let fill = app.world().get::<Children>(volume).unwrap()[1];
    assert_eq!(app.world().get::<Node>(fill).unwrap().width, Val::Percent(0.0));
}

fn key(logical_key: Key, text: Option<&str>) -> KeyboardInput {
    KeyboardInput {
        key_code: KeyCode::KeyA,
        logical_key,
        state: ButtonState::Pressed,
        text: text.map(Into::into),
        repeat: false,
        window: Entity::PLACEHOLDER,
    }
}

#[test]
fn text_boxes_are_typed_in() {
    let (mut app, camera, _) = shown_controls();
    let code = part(&mut app, "Code");
    let texts = |app: &App| -> Vec<String> {
        app.world().get::<Children>(code).unwrap().iter().map(|c| app.world().get::<Text>(c).unwrap().0.clone()).collect()
    };
    assert_eq!(texts(&app), ["Code", ""], "the hint while empty");
    click(&mut app, camera, Vec2::new(150.0, 200.0));
    assert_eq!(app.world().resource::<WidgetFocus>().0, Some(code));
    assert_eq!(texts(&app), ["", "_"], "a caret while typing");

    let typed = ["1", "2", "3", "4"].map(|t| key(Key::Character(t.into()), Some(t)));
    app.world_mut().send_event_batch(typed);
    app.world_mut().send_event(key(Key::Backspace, None));
    app.update();
    let events = app.world_mut().resource_mut::<Events<WidgetEvent>>().drain().collect::<Vec<_>>();
    assert_eq!(says(&events), [("Code".into(), WidgetSays::Changed(WidgetValue::Text("12".into())))], "three at most");

    app.world_mut().send_event(key(Key::Enter, None));
    app.update();
    let events = app.world_mut().resource_mut::<Events<WidgetEvent>>().drain().collect::<Vec<_>>();
    assert_eq!(says(&events), [("Code".into(), WidgetSays::Committed("12".into(), TextCommit::Enter))]);
    assert_eq!(app.world().resource::<WidgetFocus>().0, None);
    assert_eq!(texts(&app), ["", "12"]);

    // Left with Escape, what's typed stays; clicked off, focus lost.
    click(&mut app, camera, Vec2::new(150.0, 200.0));
    app.world_mut().send_event(key(Key::Escape, None));
    app.update();
    let events = app.world_mut().resource_mut::<Events<WidgetEvent>>().drain().collect::<Vec<_>>();
    assert_eq!(says(&events), [("Code".into(), WidgetSays::Committed("12".into(), TextCommit::Escape))]);
    click(&mut app, camera, Vec2::new(150.0, 200.0));
    let events = click(&mut app, camera, Vec2::new(5.0, 400.0));
    assert_eq!(says(&events), [("Code".into(), WidgetSays::Committed("12".into(), TextCommit::FocusLost))]);
    assert_eq!(app.world().resource::<WidgetFocus>().0, None);

    // Keys typed with nothing in focus go nowhere.
    app.world_mut().send_event(key(Key::Character("x".into()), Some("x")));
    app.update();
    assert_eq!(app.world().get::<WidgetValue>(code), Some(&WidgetValue::Text("12".into())));
}

#[test]
fn the_wheel_scrolls_the_box_under_it() {
    let (mut app, camera, _) = shown_controls();
    let list = part(&mut app, "List");
    let mut pointer = WidgetPointer { camera: Some(camera), position: Some(Vec2::new(300.0, 300.0)), scroll: -2.0, ..default() };
    *app.world_mut().resource_mut::<WidgetPointer>() = pointer.clone();
    app.update();
    assert_eq!(app.world().get::<ScrollPosition>(list).unwrap().offset_y, 40.0);
    pointer.scroll = 5.0;
    *app.world_mut().resource_mut::<WidgetPointer>() = pointer;
    app.update();
    assert_eq!(app.world().get::<ScrollPosition>(list).unwrap().offset_y, 0.0, "not above the top");
}

#[test]
fn the_window_maps_onto_the_picture() {
    let at = input::picture_point(Vec2::new(800.0, 450.0), Vec2::new(1600.0, 900.0), UVec2::new(960, 672));
    assert_eq!(at, Vec2::new(480.0, 336.0));
}

#[test]
fn the_mouse_is_on_the_screen_in_its_own_pixels() {
    use crate::render::{NosCamera, NosRenderTarget, NosScreenCamera};
    let (mut app, view) = app(432);
    let mut images = app.world_mut().resource_mut::<Assets<Image>>();
    let size = Extent3d { width: 1920, height: 1080, depth_or_array_layers: 1 };
    let screen = images.add(Image::new_fill(size, TextureDimension::D2, &[0; 4], TextureFormat::Bgra8UnormSrgb, RenderAssetUsages::default()));
    let image = app.world().get::<Camera>(view).unwrap().target.as_image().unwrap().clone();
    // A 1920 x 1080 screen at a render scale of 0.4: the 3D picture is 768 x 432.
    let target = NosRenderTarget { image, size: UVec2::new(768, 432), shown_at: UVec2::new(1920, 1080), scale: 0.4, screen: screen.clone() };
    app.world_mut().insert_resource(target);
    app.world_mut().entity_mut(view).insert(NosCamera);
    let on_screen = app.world_mut().spawn((NosScreenCamera, Camera { target: RenderTarget::Image(screen.into()), order: 5, ..default() })).id();
    *app.world_mut().resource_mut::<PictureCursor>() = PictureCursor::At(Some(Vec2::new(1500.0, 900.0)));
    app.update();
    let pointer = app.world().resource::<WidgetPointer>();
    assert_eq!(pointer.camera, Some(on_screen), "the screen's widgets answer, not the 3D picture's");
    assert_eq!(pointer.position, Some(Vec2::new(1500.0, 900.0)), "in the screen's pixels, whatever the render scale");

    // A window of 1280 x 720 points showing that screen (a scale factor of 1.5).
    let at = input::picture_point(Vec2::new(640.0, 360.0), Vec2::new(1280.0, 720.0), app.world().resource::<NosRenderTarget>().screen_size());
    assert_eq!(at, Vec2::new(960.0, 540.0));
}

// --- Part 3: elements by path ---

#[test]
fn elements_are_found_by_path() {
    let widget = sample();
    assert_eq!(widget.get(&[]).unwrap().name, "Root");
    assert_eq!(widget.get(&[0, 1]).unwrap().name, "Rec");
    assert!(widget.get(&[0, 5]).is_none());
    assert!(ElementKind::Canvas.holds_children() && !ElementKind::Text(TextLook::default()).holds_children());
}

#[test]
fn shown_parts_know_their_path() {
    let (mut app, camera) = app(480);
    app.world_mut().spawn(ShownWidget { widget: sample(), camera });
    app.update();
    let rec = part(&mut app, "Rec");
    assert_eq!(app.world().get::<WidgetPart>(rec).unwrap().path, [0, 1]);
}

// --- Part 4b: animations (played on elements, see `element.rs`'s tests) ---

#[test]
fn tracks_blink_fade_and_move() {
    let track = |change: Change| Track { change, ease: Ease::Linear };
    let fade = WidgetAnimation { length: 1.0, tracks: vec![track(Change::Fade { from: 1.0, to: 0.0 })], ..default() };
    let blink = WidgetAnimation { looping: true, tracks: vec![track(Change::Blink { every: 1.0, shown: 0.5 })], ..default() };
    let slide = WidgetAnimation { length: 2.0, tracks: vec![track(Change::Move { from: [0.0, 0.0], to: [100.0, 0.0] })], ..default() };
    assert_eq!(fade.opacity(&fade.tracks[0], 0.25), Some(0.75));
    assert_eq!(fade.opacity(&fade.tracks[0], 3.0), Some(0.0), "held at the end");
    assert_eq!(blink.opacity(&blink.tracks[0], 1.2), Some(1.0));
    assert_eq!(blink.opacity(&blink.tracks[0], 1.7), Some(0.0));
    assert_eq!(slide.offset(&slide.tracks[0], 1.0), Some(Vec2::new(50.0, 0.0)));
    assert_eq!(slide.opacity(&slide.tracks[0], 1.0), None);
    assert_eq!(Ease::InOut.apply(0.5), 0.5);
    assert!(Ease::In.apply(0.5) < 0.5 && Ease::Out.apply(0.5) > 0.5);
}
