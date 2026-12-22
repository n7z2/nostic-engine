//! Pause and Step while playing: the editor holds the game still to look at it
//! and lets one frame by at a time (`nos_engine::pause`'s `set_held` and
//! `step_frame`; Unreal: Pause and its frame step in Play In Editor). It's apart
//! from a pause of the game's own (`world.set_paused`, a menu's): Resume lifts
//! only the editor's, and the game isn't told of it.
//!
//! The mouse is the editor's while the game is held, to click Step with, and goes
//! back to the game as it goes on (while the view is detached from the player,
//! `detach`, it's the editor's either way). A cursor the game hides is hidden only
//! over the viewport ([`hide_cursor_over_viewport`]). A sign in the viewport says it's paused, and
//! by whom ([`pause_sign`]).

use bevy::{prelude::*, window::PrimaryWindow};
use bevy_egui::egui;
use nos_engine::{
    actor::PlaySet,
    detached_view::{is_view_detached, view_detached},
    game_window::{games_window, is_input_away, OwnWindow},
    pause::{is_held, not_held, set_held, GamePause},
    player::{is_mouse_captured, set_mouse_captured, InputMode, PlayerInput, PlayerKeysSet},
    widget::WidgetSet,
    EngineMode,
};

use crate::{
    theme::{self, icons},
    ui::EditorState,
};

/// Whether the mouse is the game's while the editor has it: the game sees it so
/// in a frame let by, and gets it back as it goes on.
#[derive(Resource, Default)]
struct MouseToGiveBack(bool);

pub fn build(app: &mut App) {
    app.init_resource::<MouseToGiveBack>()
        .add_systems(
            PreUpdate,
            lend_mouse
                .run_if(in_state(EngineMode::Playing))
                .run_if(held)
                .run_if(not_held)
                .run_if(not(view_detached))
                // How far the mouse moved is worked out before: the editor's, so
                // the view doesn't turn by it.
                .after(PlayerKeysSet)
                .before(WidgetSet::Pointer),
        )
        .add_systems(
            Update,
            (note_mouse.run_if(not_held), free_mouse)
                .chain()
                .run_if(in_state(EngineMode::Playing))
                .run_if(held)
                .run_if(not(view_detached))
                .after(PlaySet::Camera),
        )
        .add_systems(
            PostUpdate,
            hide_cursor_over_viewport
                .run_if(in_state(EngineMode::Playing))
                .run_if(not(held))
                .run_if(not(view_detached))
                // There it's hidden all over, and shows over the editor's.
                .run_if(not(resource_exists::<OwnWindow>)),
        )
        .add_systems(OnExit(EngineMode::Playing), |mut mouse: ResMut<MouseToGiveBack>| mouse.0 = false);
}

/// A run condition: the editor holds the game, also while a frame of it goes by.
pub fn held(pause: Option<Res<GamePause>>) -> bool {
    pause.is_some_and(|p| p.is_held())
}

/// The Pause button: holds the game, or lets it go on (Resume). Held, the mouse
/// is freed once this frame's game is done ([`free_mouse`]).
pub fn pause_or_resume(world: &mut World) {
    let hold = !is_held(world);
    set_held(world, hold);
    if !hold && !is_view_detached(world) {
        give_mouse_back(world);
    }
}

/// A frame of the held game starts: its mouse is its own again, for what it
/// asks (`input.is_mouse_captured`) and changes.
fn lend_mouse(world: &mut World) {
    if world.resource::<MouseToGiveBack>().0 {
        set_mouse_captured(world, true);
    }
}

/// That frame is done (or the one Pause was pressed in): the mouse is as the
/// game left it, taken or freed.
fn note_mouse(world: &mut World) {
    let captured = is_mouse_captured(world);
    world.resource_mut::<MouseToGiveBack>().0 = captured;
}

/// The cursor a game hides while its mouse is free (`input.set_mouse_cursor_visible`)
/// is hidden over its picture only: over the editor's panels it shows, as in
/// Unreal's Play In Editor.
fn hide_cursor_over_viewport(
    input: Res<PlayerInput>,
    state: Option<Res<EditorState>>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
) {
    let (Some(state), Ok(mut window)) = (state, windows.single_mut()) else { return };
    if input.mode == InputMode::Game {
        return; // taken, it can't leave the viewport; freed, it always shows
    }
    let visible = input.show_mouse_cursor || !state.viewport_hovered;
    if window.cursor_options.visible != visible {
        window.cursor_options.visible = visible;
    }
}

fn set_cursor_visible(world: &mut World, visible: bool) {
    if let Some(mut window) = games_window(world) {
        if window.cursor_options.visible != visible {
            window.cursor_options.visible = visible;
        }
    }
}

/// The mouse for the editor: not taken by the game (also not a frame later, as
/// its input mode asked), its cursor shown whatever that mode says.
pub fn free_mouse(world: &mut World) {
    if is_mouse_captured(world) {
        set_mouse_captured(world, false);
        world.get_resource_or_init::<MouseToGiveBack>().0 = true;
    }
    set_cursor_visible(world, true);
}

/// The mouse as the game has it, as it goes on.
pub fn give_mouse_back(world: &mut World) {
    if std::mem::take(&mut world.get_resource_or_init::<MouseToGiveBack>().0) {
        set_mouse_captured(world, true); // nothing in a mode that keeps it free
    }
    let input = world.get_resource::<PlayerInput>().copied().unwrap_or_default();
    if input.mode != InputMode::Game && !is_input_away(world) {
        set_cursor_visible(world, input.show_mouse_cursor);
    }
}

/// Who paused the game, as the sign says it; none if it goes on.
pub fn paused_by(pause: &GamePause) -> Option<&'static str> {
    match (pause.is_held(), pause.is_paused()) {
        (true, false) => Some("in the editor"),
        (false, true) => Some("by the game"),
        (true, true) => Some("in the editor and by the game"),
        (false, false) => None,
    }
}

/// The sign at the top of the viewport while the game is paused: amber when the
/// editor holds it, a line lower where it would cover `beside` (the FPS number).
/// It's the editor's, so not in a screenshot of the game (F12). Gives where it is.
pub fn pause_sign(ui: &egui::Ui, picture: egui::Rect, beside: &[egui::Rect], pause: &GamePause) -> Option<egui::Rect> {
    let by = paused_by(pause)?;
    let colour = if pause.is_held() { theme::ACCENT } else { theme::TEXT_DIM };
    Some(sign(ui, picture, beside, (icons::PAUSE, "Paused", by), colour))
}

/// A sign at the top of the viewport while playing: an icon, what's on, and more
/// of it in grey, outlined in `colour`; below each of `beside` it would cover.
/// Gives where it is.
pub fn sign(
    ui: &egui::Ui,
    picture: egui::Rect,
    beside: &[egui::Rect],
    (icon, what, more): (&str, &str, &str),
    colour: egui::Color32,
) -> egui::Rect {
    let format = |font_id, color| egui::TextFormat { font_id, color, valign: egui::Align::Center, ..Default::default() };
    let mut text = egui::text::LayoutJob::default();
    text.append(icon, 0.0, format(egui::FontId::proportional(14.0), colour));
    text.append(what, 6.0, format(theme::bold(13.0), theme::TEXT));
    text.append(more, 5.0, format(egui::FontId::proportional(13.0), theme::TEXT_DIM));
    let words = ui.painter().layout_job(text);
    let room = egui::vec2(10.0, 5.0);
    let size = words.size() + room * 2.0;
    let mut sign = egui::Rect::from_min_size(egui::pos2(picture.center().x - size.x / 2.0, picture.top() + 10.0), size);
    for beside in beside {
        if !beside.expand(4.0).intersects(sign) {
            continue;
        }
        sign = sign.translate(egui::vec2(0.0, beside.bottom() + 6.0 - sign.top()));
    }
    let painter = ui.painter().with_clip_rect(picture);
    painter.rect(sign, 6.0, theme::BG_BAR, egui::Stroke::new(1.0_f32, colour), egui::StrokeKind::Inside);
    painter.galley(sign.min + room, words, theme::TEXT);
    sign
}

/// While editing lit per pixel, a sign at the viewport's top left that the
/// lighting needs baking again (Unreal: "LIGHTING NEEDS TO BE REBUILT"), with how
/// many static objects' parts and lights changed since the last bake. Gives where it is.
pub fn unbaked_sign(ui: &egui::Ui, picture: egui::Rect, unbaked: &nos_engine::lightmap::UnbakedLighting) -> Option<egui::Rect> {
    if !unbaked.needs_baking() {
        return None;
    }
    let more = unbaked_words(unbaked);
    let format = |font_id, color| egui::TextFormat { font_id, color, valign: egui::Align::Center, ..Default::default() };
    let mut text = egui::text::LayoutJob::default();
    text.append(icons::WARNING, 0.0, format(egui::FontId::proportional(14.0), theme::WARNING));
    text.append("Lighting needs baking", 6.0, format(theme::bold(13.0), theme::TEXT));
    text.append(&more, 5.0, format(egui::FontId::proportional(13.0), theme::TEXT_DIM));
    let words = ui.painter().layout_job(text);
    let room = egui::vec2(10.0, 5.0);
    let sign = egui::Rect::from_min_size(picture.left_top() + egui::vec2(10.0, 10.0), words.size() + room * 2.0);
    let painter = ui.painter().with_clip_rect(picture);
    painter.rect(sign, 6.0, theme::BG_BAR, egui::Stroke::new(1.0_f32, theme::WARNING), egui::StrokeKind::Inside);
    painter.galley(sign.min + room, words, theme::TEXT);
    Some(sign)
}

/// What [`unbaked_sign`] says after its title.
fn unbaked_words(unbaked: &nos_engine::lightmap::UnbakedLighting) -> String {
    let many = |count: usize, one: &str| match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        _ => Some(format!("{count} {one}s")),
    };
    let bounds = (unbaked.bounds > 0).then(|| format!("{} Bake Bounds", unbaked.bounds));
    let what: Vec<String> = [many(unbaked.parts, "static part"), many(unbaked.lights, "light"), bounds].into_iter().flatten().collect();
    let what = match what.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, before)) => format!("{} and {last}", before.join(", ")),
        None => String::new(),
    };
    format!("{what} not as baked: Build > Bake Lighting")
}

#[cfg(test)]
mod tests {
    use super::*;
    use nos_engine::{pause::set_paused, testing::test_app};

    #[test]
    fn the_unbaked_sign_says_how_many_and_what_to_do_at_the_top_left() {
        use nos_engine::lightmap::UnbakedLighting;
        let words = |parts, lights| unbaked_words(&UnbakedLighting { parts, lights, bounds: 0 });
        assert_eq!(words(4, 0), "4 static parts not as baked: Build > Bake Lighting");
        assert_eq!(words(1, 2), "1 static part and 2 lights not as baked: Build > Bake Lighting");
        assert_eq!(words(0, 1), "1 light not as baked: Build > Bake Lighting");
        let bounds = |parts, bounds| unbaked_words(&UnbakedLighting { parts, lights: 1, bounds });
        assert_eq!(bounds(0, 1), "1 light and 1 Bake Bounds not as baked: Build > Bake Lighting");
        assert_eq!(bounds(3, 2), "3 static parts, 1 light and 2 Bake Bounds not as baked: Build > Bake Lighting");
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let picture = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(640.0, 360.0));
        let mut shown = [None, None];
        for _ in 0..2 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    shown = [UnbakedLighting::default(), UnbakedLighting { parts: 4, lights: 1, bounds: 0 }].map(|unbaked| unbaked_sign(ui, picture, &unbaked));
                });
            });
        }
        assert_eq!(shown[0], None, "nothing to bake");
        let sign = shown[1].unwrap();
        assert_eq!(sign.left_top(), picture.left_top() + egui::vec2(10.0, 10.0));
        assert!(picture.contains_rect(sign), "{sign:?}");
    }

    /// The texts of the sign over a 640 by 360 viewport, and where it is.
    fn sign(pause: &GamePause) -> Option<(String, egui::Rect)> {
        sign_beside(pause, None)
    }

    fn sign_beside(pause: &GamePause, beside: Option<egui::Rect>) -> Option<(String, egui::Rect)> {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::fonts());
        let picture = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(640.0, 360.0));
        let mut output = None;
        for _ in 0..2 {
            output = Some(ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    pause_sign(ui, picture, beside.as_slice(), pause);
                });
            }));
        }
        output?.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect())),
            _ => None,
        })
    }

    #[test]
    fn a_cursor_the_game_hides_shows_over_the_panels() {
        use nos_engine::player::set_input_mode;
        let mut app = nos_engine::testing::test_app_with(60.0, (nos_engine::widget::WidgetPlugin, build));
        app.init_resource::<EditorState>();
        let window = app.world_mut().spawn((Window::default(), PrimaryWindow)).id();
        app.update();
        let shows = |app: &mut App, over_viewport: bool| {
            app.world_mut().resource_mut::<EditorState>().viewport_hovered = over_viewport;
            app.update();
            app.update();
            app.world().get::<Window>(window).unwrap().cursor_options.visible
        };
        assert!(!shows(&mut app, false), "taken by the game: nowhere");
        set_input_mode(app.world_mut(), InputMode::GameAndWidgets);
        assert!(!shows(&mut app, true) && shows(&mut app, false) && !shows(&mut app, true));
        app.world_mut().resource_mut::<PlayerInput>().show_mouse_cursor = true;
        assert!(shows(&mut app, true) && shows(&mut app, false));
        set_input_mode(app.world_mut(), InputMode::Game);
        assert!(!shows(&mut app, false), "taken again");
    }

    #[test]
    fn the_sign_says_who_paused_the_game() {
        let mut app = test_app(60.0);
        let said = |app: &App| sign(app.world().resource::<GamePause>());
        assert_eq!(said(&app), None);
        set_paused(app.world_mut(), true);
        assert!(said(&app).unwrap().0.ends_with("Pausedby the game"));
        pause_or_resume(app.world_mut());
        let (text, at) = said(&app).unwrap();
        assert!(text.ends_with("Pausedin the editor and by the game"), "{text}");
        assert!((at.center().x - 420.0).abs() < 2.0 && at.top() > 55.0 && at.bottom() < 90.0, "in the middle, at the top: {at:?}");
        // The FPS number in the corner: lower only if it would reach it.
        let fps = |left: f32| Some(egui::Rect::from_min_max(egui::pos2(left, 58.0), egui::pos2(730.0, 72.0)));
        let beside = |fps| sign_beside(app.world().resource::<GamePause>(), fps).unwrap().1;
        assert_eq!(beside(fps(600.0)), at);
        let lower = beside(fps(at.right() - 10.0));
        assert!(lower.top() > 72.0 && lower.center().x == at.center().x, "{lower:?}");
        // Resume lifts the editor's only.
        pause_or_resume(app.world_mut());
        assert!(said(&app).unwrap().0.ends_with("Pausedby the game"));
        set_paused(app.world_mut(), false);
        pause_or_resume(app.world_mut());
        assert!(said(&app).unwrap().0.ends_with("Pausedin the editor"));
    }
}
