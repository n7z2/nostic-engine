use std::path::PathBuf;

use bevy::window::WindowFocused;
use nos_engine::{
    actor::{Curves, DataAssets},
    prelude::*,
    testing::test_app_with,
};

use super::*;
use crate::{history::EditorHistory, menu};

const PATH: &str = "Lamps/Flicker.curve.ron";

/// A number curve of each kind of key: a switch, a straight line, two smooth ones.
const FLICKER: &str = "(kind: Number, channels: [(keys: [
    (time: 0.0, value: 0.0, interpolation: Constant),
    (time: 0.5, value: 1.0, interpolation: Linear),
    (time: 1.0, value: 0.2),
    (time: 2.0, value: 1.0),
])])";

/// An editor with assets of its own and their curve.
struct Editor {
    app: App,
    root: PathBuf,
    ctx: egui::Context,
    time: f64,
    /// The keys held, as egui gets them with each frame.
    modifiers: egui::Modifiers,
}

impl Drop for Editor {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Editor {
    fn new(test: &str) -> Self {
        let root = std::env::temp_dir().join(format!("nos_curve_tab_{test}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut app = test_app_with(60.0, |_: &mut App| {});
        app.insert_state(EngineMode::Editing).init_resource::<EditorState>().init_resource::<EditorHistory>();
        app.init_resource::<CurrentLevel>().init_resource::<Events<WindowFocused>>();
        crate::data_assets::build(&mut app);
        app.world_mut().resource_mut::<DataAssets>().read_from(&root);
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let editor = Self { app, root, ctx, time: 0.0, modifiers: default() };
        editor.write(FLICKER);
        editor
    }

    fn write(&self, text: &str) {
        write_safely(&self.root.join(PATH), text).unwrap();
    }

    /// The curve as its file says.
    fn file(&self) -> Curve {
        Curve::load(&self.root.join(PATH)).unwrap()
    }

    fn curves(&mut self) -> Mut<'_, OpenCurves> {
        self.app.world_mut().resource_mut::<EditorState>().map_unchanged(|state| &mut state.data.curves)
    }

    /// Opened as a double click in Assets opens it.
    fn open(&mut self) {
        crate::content::open_asset(self.app.world_mut(), PATH);
        assert_eq!(self.curves().open.len(), 1);
        self.draw(vec![]);
    }

    /// `f` done to the open one.
    fn with<R>(&mut self, f: impl FnOnce(&mut OpenCurve) -> R) -> R {
        let mut curves = self.curves();
        f(&mut curves.open[0])
    }

    fn keys(&mut self) -> Vec<(f32, f32)> {
        self.curves().open[0].now.channels[0].keys.iter().map(|key| (key.time, key.value)).collect()
    }

    fn undo_label(&mut self) -> Option<String> {
        self.app.world().resource::<EditorState>().data.now().undo
    }

    fn toasts(&self) -> Vec<String> {
        self.app.world().resource::<EditorState>().toasts.list().iter().map(|t| format!("{} {}", t.text, t.sub_text)).collect()
    }

    /// Draws the tab, `events` coming in; gives what's written in it and where.
    fn draw(&mut self, events: Vec<egui::Event>) -> Vec<(String, egui::Rect)> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 700.0));
        self.time += 0.02;
        let input = egui::RawInput { events, screen_rect: Some(screen), time: Some(self.time), modifiers: self.modifiers, ..default() };
        let (ctx, root) = (self.ctx.clone(), self.root.clone());
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| tab_in(ui, self.app.world_mut(), &root));
        });
        written(&output)
    }

    fn says(&mut self, what: &str) -> bool {
        self.draw(vec![]).iter().any(|(text, _)| text.contains(what))
    }

    /// Where the time and value are on the graph, as it was last drawn.
    fn on_graph(&mut self, time: f32, value: f32) -> egui::Pos2 {
        self.with(|one| one.view.unwrap().to_screen(one.plot, time, value))
    }

    fn press(&mut self, at: egui::Pos2, pressed: bool, modifiers: egui::Modifiers) {
        self.draw(vec![egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers }]);
    }

    /// A click, long enough after the last that it's one of its own (not a double click).
    fn click_at(&mut self, at: egui::Pos2, modifiers: egui::Modifiers) {
        self.time += 0.5;
        self.modifiers = modifiers;
        self.draw(vec![egui::Event::PointerMoved(at)]);
        self.press(at, true, modifiers);
        self.press(at, false, modifiers);
        self.modifiers = default();
        self.draw(vec![]);
    }

    fn double_click_at(&mut self, at: egui::Pos2) {
        self.time += 0.5;
        self.draw(vec![egui::Event::PointerMoved(at)]);
        for _ in 0..2 {
            self.press(at, true, default());
            self.press(at, false, default());
        }
        self.draw(vec![]);
    }

    /// Drags with the left button from `from` to `to`, in a few moves.
    fn drag(&mut self, from: egui::Pos2, to: egui::Pos2) {
        self.time += 0.5;
        self.draw(vec![egui::Event::PointerMoved(from)]);
        self.press(from, true, default());
        for nth in 1..=4 {
            self.draw(vec![egui::Event::PointerMoved(from + (to - from) * nth as f32 / 4.0)]);
        }
        self.press(to, false, default());
        self.draw(vec![]);
    }

    fn click(&mut self, what: &str) {
        let drawn = self.draw(vec![]);
        let at = drawn.iter().rev().find(|(text, _)| text == what).unwrap_or_else(|| panic!("{what} in {drawn:?}")).1.center();
        self.click_at(at, default());
    }

    /// A command of the menus or its keys, as the menu runs it.
    fn command(&mut self, command: MenuCommand) {
        menu::run(self.app.world_mut(), command);
        self.draw(vec![]);
    }
}

fn written(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
    let text = |shape: &egui::epaint::ClippedShape| match &shape.shape {
        egui::Shape::Text(t) => Some((t.galley.text().to_owned(), egui::Rect::from_min_size(t.pos, t.galley.size()))),
        _ => None,
    };
    output.shapes.iter().filter_map(text).collect()
}

#[test]
fn opened_from_assets_its_keys_are_drawn_on_a_graph_framed_with_rulers() {
    let mut e = Editor::new("open");
    e.open();
    assert!(e.says("Number curve  ·  4 keys  ·  Lamps/Flicker.curve.ron"));
    assert!(e.says("CHANNELS") && e.says("Value   4 keys") && e.says("Before") && e.says("Hold"));
    assert!(e.says("Click a key on the graph to choose it"), "no key chosen yet");
    assert!(e.says("0.5") && e.says("1.0"), "the rulers' numbers");
    let view = e.curves().open[0].view.unwrap();
    assert!(view.t0 < 0.0 && view.t1 > 2.0 && view.v0 < 0.0 && view.v1 > 1.0, "every key in sight: {view:?}");
    // Zoomed in, F frames all of it again.
    let middle = e.on_graph(1.0, 0.5);
    e.draw(vec![egui::Event::PointerMoved(middle), egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, 200.0), modifiers: default() }]);
    for _ in 0..60 {
        e.draw(vec![]);
    }
    let zoomed = e.curves().open[0].view.unwrap();
    assert!(zoomed.t1 - zoomed.t0 < view.t1 - view.t0, "the wheel zooms in: {zoomed:?}");
    e.draw(vec![egui::Event::Key { key: egui::Key::F, physical_key: None, pressed: true, repeat: false, modifiers: default() }]);
    e.draw(vec![]);
    assert_eq!(e.curves().open[0].view.unwrap(), view);
    // A vector curve's channels each with their own line.
    write_safely(&e.root.join("Lamps/Sway.curve.ron"), "(kind: Vector, channels: [(keys: [(time: 0.0, value: 1.0)])])").unwrap();
    crate::content::open_asset(e.app.world_mut(), "Lamps/Sway.curve.ron");
    assert!(e.says("X   1 key") && e.says("Y   0 keys") && e.says("Z   0 keys"));
}

#[test]
fn keys_are_added_chosen_dragged_and_deleted_each_a_step_then_saved() {
    let mut e = Editor::new("keys");
    e.open();
    // A double click where there's no key adds one there, chosen.
    let at = e.on_graph(1.5, 0.3);
    e.double_click_at(at);
    assert_eq!(e.keys().len(), 5);
    assert_eq!(e.undo_label().as_deref(), Some("Add Key"));
    let added = e.keys()[3];
    assert!((added.0 - 1.5).abs() < 0.02 && (added.1 - 0.3).abs() < 0.02, "in order of time: {:?}", e.keys());
    assert_eq!(e.curves().open[0].chosen, BTreeSet::from([(0, 3)]));
    assert!(e.says("Flicker*") && e.says("Time"), "unsaved, its time and value under Key");
    // Dragged, it moves.
    let (from, to) = (e.on_graph(0.5, 1.0), e.on_graph(0.7, 0.8));
    e.drag(from, to);
    let moved = e.keys()[1];
    assert!((moved.0 - 0.7).abs() < 0.02 && (moved.1 - 0.8).abs() < 0.02, "{moved:?}");
    assert_eq!(e.undo_label().as_deref(), Some("Move Key"));
    assert_eq!(e.curves().open[0].chosen, BTreeSet::from([(0, 1)]));
    // A click where there's none chooses none; one on a key, it; Shift adds another.
    let empty = e.on_graph(0.25, 0.9);
    e.click_at(empty, default());
    assert!(e.curves().open[0].chosen.is_empty());
    let (first, last) = (e.on_graph(0.0, 0.0), e.on_graph(2.0, 1.0));
    e.click_at(first, default());
    e.click_at(last, egui::Modifiers::SHIFT);
    assert_eq!(e.curves().open[0].chosen, BTreeSet::from([(0, 0), (0, 4)]));
    // A box over the graph chooses those in it.
    let (corner, other) = (e.on_graph(0.6, 1.1), e.on_graph(1.7, 0.1));
    e.drag(corner, other);
    assert_eq!(e.curves().open[0].chosen, BTreeSet::from([(0, 1), (0, 2), (0, 3)]));
    // Delete, while the tab has the keys, deletes them.
    assert!(e.menu_now().curve_keys && MenuCommand::Delete.why_not(&e.menu_now()).is_none());
    e.command(MenuCommand::Delete);
    assert_eq!(e.keys(), [(0.0, 0.0), (2.0, 1.0)]);
    assert_eq!(e.undo_label().as_deref(), Some("Delete Keys"));
    e.command(MenuCommand::Undo);
    assert_eq!(e.keys().len(), 5);
    // Saved, as it is here.
    e.command(MenuCommand::SaveData);
    assert_eq!(e.file(), e.curves().open[0].now.clone());
    assert!(!e.says("Flicker*") && e.toasts().iter().any(|toast| toast.contains("Saved Flicker")));
}

impl Editor {
    fn menu_now(&self) -> crate::menu::MenuContext {
        let world = self.app.world();
        crate::menu::MenuContext::new(false, world.resource::<EditorState>(), world.resource::<EditorHistory>(), &default())
    }
}

/// 3a's review: a Manual key with two different tangents acts as a Split one, so the tab
/// keeps a Manual key's two equal.
#[test]
fn a_manual_keys_tangents_stay_one_line_a_split_keys_each_its_own() {
    let mut e = Editor::new("tangents");
    e.open();
    let (auto, key) = e.with(|one| {
        one.chosen = BTreeSet::from([(0, 2)]);
        let (_, auto) = one.now.channels[0].tangents(2);
        one.set_tangents(CurveTangents::Manual);
        (auto, one.now.channels[0].keys[2])
    });
    assert_eq!((key.tangents, key.arrive, key.leave), (CurveTangents::Manual, auto, auto), "as Auto had it, as set now");
    assert_eq!(e.undo_label().as_deref(), Some("Set Tangents"));
    // Its handle dragged up: both sides turn.
    e.draw(vec![]);
    let handle = e.with(|one| handles(one, one.view.unwrap(), one.plot).into_iter().find(|(key, leave, ..)| *key == (0, 2) && *leave).unwrap().3);
    e.drag(handle, handle + egui::vec2(0.0, -30.0));
    let key = e.curves().open[0].now.channels[0].keys[2];
    assert!(key.tangents == CurveTangents::Manual && key.arrive == key.leave && key.leave > auto + 0.1, "{key:?}");
    assert_eq!(e.undo_label().as_deref(), Some("Turn Tangent"));
    // Split: each its own.
    e.with(|one| {
    one.set_tangents(CurveTangents::Split);
    one.set_tangent((0, 2), false, -3.0);
    one.settle();
    let key = one.now.channels[0].keys[2];
    assert_eq!((key.arrive, key.tangents), (-3.0, CurveTangents::Split));
    assert!(key.leave > auto, "the other side as it was");
    // Split back to Manual takes the leave tangent for both.
    one.set_tangents(CurveTangents::Manual);
    let key = one.now.channels[0].keys[2];
    assert_eq!(key.arrive, key.leave);
    // Auto: nothing set is written.
    one.set_tangents(CurveTangents::Auto);
    let text = one.now.to_text().unwrap();
    assert!(!text.contains("arrive") && !text.contains("tangents"), "{text}");
    });
}

#[test]
fn interpolation_tangents_and_before_and_after_come_from_dropdowns() {
    let mut e = Editor::new("dropdowns");
    e.open();
    // After's dropdown (the last Hold drawn), then Repeat in it.
    e.click("Hold");
    e.click("Repeat");
    assert_eq!(e.curves().open[0].now.channels[0].after, CurveExtrapolation::Repeat);
    assert_eq!(e.undo_label().as_deref(), Some("Set After"));
    e.with(|one| {
        one.set_outside(0, true, CurveExtrapolation::Extend);
        one.chosen = BTreeSet::from([(0, 0), (0, 1)]);
    });
    e.draw(vec![]);
    assert!(e.says("2 KEYS") && e.says("Several"), "two keys of two interpolations");
    e.click("Several");
    e.click("Smooth");
    let keys = e.curves().open[0].now.channels[0].keys.clone();
    assert!(keys[..2].iter().all(|key| key.interpolation == CurveInterpolation::Smooth));
    assert_eq!(e.undo_label().as_deref(), Some("Set Interpolation"));
    e.command(MenuCommand::SaveData);
    let file = e.file();
    assert_eq!((file.channels[0].before, file.channels[0].after), (CurveExtrapolation::Extend, CurveExtrapolation::Repeat));
}

#[test]
fn a_file_changed_outside_is_read_again_or_asked_about_and_closing_asks() {
    let mut e = Editor::new("outside");
    e.open();
    let changed = FLICKER.replace("value: 0.2", "value: 0.4");
    e.write(&changed);
    e.curves().open[0].doc.stamp = None;
    let root = e.root.clone();
    assert!(e.curves().open[0].look_now(&root), "taken over, nothing being unsaved");
    assert_eq!(e.curves().open[0].now, Curve::from_text(&changed).unwrap());
    assert_eq!(e.undo_label().as_deref(), Some("Change of the File"));
    // With unsaved changes here, the person chooses.
    let at = e.on_graph(1.5, 0.3);
    e.double_click_at(at);
    e.write(FLICKER);
    e.curves().open[0].doc.stamp = None;
    assert!(!e.curves().open[0].look_now(&root));
    assert!(e.says("Its file was changed outside the editor"));
    e.command(MenuCommand::SaveData);
    assert!(e.toasts().iter().any(|toast| toast.contains("choose which to keep in the Curve tab")), "not written over");
    e.click("Use the File's");
    assert_eq!(e.keys().len(), 4);
    // Closed with unsaved changes, it asks.
    e.double_click_at(at);
    e.click(icons::X);
    assert_eq!(e.curves().closing.as_deref(), Some(PATH));
    assert!(e.says("Save the changes to Flicker?"));
    e.click("Don't save");
    assert!(e.curves().open.is_empty() && e.curves().closing.is_none());
    assert_eq!(e.file(), Curve::from_text(FLICKER).unwrap());
}

#[test]
fn play_reads_it_as_it_is_here_and_each_change_while_playing() {
    let mut e = Editor::new("play");
    e.open();
    let at = e.on_graph(1.5, 0.3);
    e.double_click_at(at);
    e.app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Playing);
    nos_engine::testing::run(&mut e.app, 0.05);
    let keys = |e: &Editor| e.app.world().resource::<Curves>().get(PATH).map(|curve| curve.channels[0].keys.len());
    assert_eq!(keys(&e), Some(5), "unsaved, as it is here");
    assert!(e.says("The game sees changes here as they're made"));
    // Play took the keys: a click in the tab gives them back.
    let empty = e.on_graph(0.25, 0.9);
    e.click_at(empty, default());
    e.curves().open[0].chosen = BTreeSet::from([(0, 0)]);
    e.command(MenuCommand::Delete);
    nos_engine::testing::run(&mut e.app, 0.05);
    assert_eq!(keys(&e), Some(4), "read again at once");
    // Closed without saving, the game has what's saved again.
    e.double_click_at(empty);
    nos_engine::testing::run(&mut e.app, 0.05);
    assert_eq!(keys(&e), Some(5));
    e.click(icons::X);
    e.click("Don't save");
    nos_engine::testing::run(&mut e.app, 0.05);
    assert_eq!(e.app.world().resource::<Curves>().get(PATH), Some(&Curve::from_text(FLICKER).unwrap()), "as saved");
    nos_engine::testing::stop(&mut e.app);
    assert!(e.curves().open.is_empty());
}

#[test]
fn new_curves_of_each_kind_are_made_empty_in_assets() {
    let e = Editor::new("new");
    for kind in [CurveKind::Number, CurveKind::Vector, CurveKind::Colour] {
        let path = new_asset(&e.root, "Lamps", kind).unwrap();
        let made = Curve::load(&e.root.join(&path)).unwrap();
        assert_eq!(made, Curve::new(kind), "{path}");
    }
    assert!(e.root.join("Lamps/New Curve.curve.ron").is_file());
    assert!(new_asset(&e.root, "levels", CurveKind::Number).is_err(), "not where levels go");
}

/// Drawn every frame, a channel's line has a point at most every few pixels, however far
/// it's zoomed out or in and however it goes on past its keys.
#[test]
fn a_channel_is_drawn_with_a_bounded_number_of_points() {
    let mut channel = Curve::from_text(FLICKER).unwrap().channels.remove(0);
    (channel.before, channel.after) = (CurveExtrapolation::PingPong, CurveExtrapolation::Repeat);
    let plot = egui::Rect::from_min_size(egui::pos2(50.0, 0.0), egui::vec2(800.0, 400.0));
    for view in [View { t0: -1000.0, t1: 1000.0, v0: -1.0, v1: 2.0 }, View { t0: 0.99, t1: 1.01, v0: 0.0, v1: 1.0 }, View { t0: -1.0, t1: 3.0, v0: 0.0, v1: 1.0 }] {
        let (inside, outside) = channel_lines(&channel, view, plot);
        let points = inside.len() + outside.iter().map(Vec::len).sum::<usize>();
        let most = (plot.width() / PIXELS_PER_POINT) as usize + 3 * channel.keys.len() + 8;
        assert!(points <= most && points > 2, "{points} points for {view:?}");
    }
    // Past its keys it's drawn as it goes on there: repeated after.
    let view = View { t0: -1.0, t1: 5.0, v0: 0.0, v1: 1.0 };
    let (_, outside) = channel_lines(&channel, view, plot);
    let after = outside.last().unwrap();
    let at = |time: f32| view.to_screen(plot, time, channel.value_at(time).unwrap());
    assert!(after.iter().any(|point| point.distance(at(3.5)) < 2.0), "repeated after its last key");
}

#[test]
fn a_ruler_draws_a_bounded_number_of_lines_at_any_view() {
    // Far from 0 and zoomed in, where a step added to a number no longer changes it.
    for (from, to, pixels, every) in [(1000.0, 1000.0001, 1200.0, 90.0), (300.0, 300.00001, 600.0, 40.0), (86400.0, 86400.04, 1200.0, 90.0)] {
        let lines = ruler_lines(from, to, ruler_step(to - from, pixels, every));
        assert!(lines.len() <= RULER_LINES, "{from}..{to}: {} lines", lines.len());
        assert!(lines.iter().all(|line| (from..=to).contains(line)), "{from}..{to}: {lines:?}");
    }
    // A step far too small for the view, or a huge one.
    assert_eq!(ruler_lines(0.0, 1e6, 1e-6).len(), RULER_LINES);
    assert!(ruler_lines(-1e30, 1e30, ruler_step(2e30, 600.0, 40.0)).len() <= RULER_LINES);
    // None when the step isn't a number above 0.
    for step in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(ruler_lines(0.0, 1.0, step).is_empty(), "step {step}");
    }
    assert_eq!(ruler_lines(0.0, 1.0, 0.25), vec![0.0, 0.25, 0.5, 0.75, 1.0]);
}

#[test]
fn zooming_in_far_from_zero_stops_where_the_numbers_run_out_and_a_pan_there_too() {
    let plot = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1200.0, 600.0));
    let mut view = View { t0: 86399.0, t1: 86401.0, v0: 299.0, v1: 301.0 };
    for _ in 0..200 {
        view.zoom(plot, plot.center(), 0.5, 0.5);
    }
    let (time, value) = (view.t1 - view.t0, view.v1 - view.v0);
    assert!(time >= 86400.0 * 1e-5 * 0.99 && time < 2.0, "time range {time}");
    assert!(value >= 300.0 * 1e-5 * 0.99 && value < 2.0, "value range {value}");
    // Near 0 the least is a ten-thousandth.
    let mut near = View { t0: -1.0, t1: 1.0, v0: -1.0, v1: 1.0 };
    for _ in 0..200 {
        near.zoom(plot, plot.center(), 0.5, 0.5);
    }
    assert!(near.t1 - near.t0 >= 1e-4 && near.t1 - near.t0 < 2e-4, "{near:?}");
    // Panned far out, the same width would shrink: it stops instead.
    let mut far = View { t0: 0.0, t1: 0.01, v0: 0.0, v1: 0.01 };
    for _ in 0..10_000 {
        far.pan(plot, egui::vec2(-1200.0, 600.0));
    }
    assert!(far.t1 - far.t0 >= least_range(far.t0, far.t1) && far.t0 < 2000.0, "{far:?}");
    assert!(far.v1 - far.v0 >= least_range(far.v0, far.v1) && far.v0 < 2000.0, "{far:?}");
}
