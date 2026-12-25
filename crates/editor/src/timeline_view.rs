//! What the **Timeline** shows in the viewport while a sequence is open in it, as Unreal's
//! Sequencer does: the view through the camera cut at the playhead (Unreal: Lock Viewport to
//! Camera Cuts), with its letterbox, and the subtitle line there.
//!
//! - Scrubbed or playing, the viewport looks through the Camera (or object) cut to, with its
//!   field of view and the bars of its Letterbox, blending between cuts as the game does
//!   (`nos_engine::anim::sequence::cut_view`). Before the first cut it keeps its own view.
//! - The way back to the viewport's own view: the eye on the Camera Cuts track (off: never
//!   through a cut), the x on the viewport's sign, or flying or moving the viewport (right
//!   mouse, F), which goes on from there (Unreal: moving the viewport ends its lock). The viewport's own view is put back where it was when
//!   it stops looking through, as the tab closes and as Play starts.
//! - The sequence's subtitle line at the playhead is written over the bottom of the picture.
//!   Its sounds aren't played: the editor stays silent unless a sound is played on purpose
//!   (the Sound tab).

use bevy::prelude::*;
use bevy_egui::egui;
use nos_engine::anim::sequence::{cut_view, ActiveSequence, CameraView};

use crate::{
    camera::EditorCamera,
    layout::{EditorLayout, EditorTab},
    theme::{self, icons},
    ui::EditorState,
    viewport::{ShownView, ViewportSettings},
};

/// What the Timeline shows in the viewport now, and the viewport's own view kept meanwhile.
#[derive(Resource)]
pub struct TimelineView {
    /// The viewport looks through the camera cuts (the eye on the Camera Cuts track); off,
    /// it keeps its own view. Unreal: Lock Viewport to Camera Cuts.
    pub look_through: bool,
    /// The viewport's own view, while it looks through a cut: put back after.
    kept: Option<Kept>,
    /// The object it looks through now.
    through: Option<String>,
    /// How much of the picture the cut's takes, across and down (its letterbox).
    frame: Vec2,
    /// The sequence's subtitle line at the playhead.
    line: Option<String>,
    /// Where it put the viewport's camera last, to see it moved by something else (F).
    put_at: Option<Transform>,
}

impl Default for TimelineView {
    fn default() -> Self {
        Self { look_through: true, kept: None, through: None, frame: Vec2::ONE, line: None, put_at: None }
    }
}

impl TimelineView {
    /// The object the viewport looks through now, if it does.
    pub fn through(&self) -> Option<&str> {
        self.through.as_deref()
    }

    /// The subtitle line written over the viewport now.
    pub fn line(&self) -> Option<&str> {
        self.line.as_deref()
    }
}

/// The editor camera's view, as it was.
struct Kept {
    at: Transform,
    turn: EditorCamera,
    projection: Projection,
}

/// The editor's own camera: where it is, and its lens.
fn editor_camera(world: &mut World) -> Option<(Entity, Transform, Projection)> {
    let mut cameras = world.query_filtered::<(Entity, &Transform, &Projection), With<EditorCamera>>();
    cameras.iter(world).next().map(|(e, at, lens)| (e, *at, lens.clone()))
}

fn fov_of(projection: &Projection) -> Option<f32> {
    match projection {
        Projection::Perspective(lens) => Some(lens.fov),
        _ => None,
    }
}

/// Each frame while editing: the viewport through the cut at the Timeline's playhead (while
/// the tab is open, the view is a perspective one and the eye is on), else its own; and the
/// line at the playhead.
pub fn show_timeline_view(world: &mut World) {
    let open = world.get_resource::<EditorLayout>().is_some_and(|layout| layout.is_open(EditorTab::Timeline));
    let line = world.get_resource::<ActiveSequence>().filter(|_| open).and_then(|active| {
        let (key, _) = active.sequence.subtitle_at(active.time)?;
        Some(key.text.clone()).filter(|text| !text.trim().is_empty())
    });
    let Some(mut view) = world.get_resource_mut::<TimelineView>() else { return };
    if view.line != line {
        view.line = line;
    }
    // Flying the viewport (right mouse over it) flies on from the cut, in its own view; so
    // does the viewport moved otherwise (F, Focus Selected), from where it was moved to.
    let flies = world.get_resource::<ButtonInput<MouseButton>>().is_some_and(|mouse| mouse.just_pressed(MouseButton::Right));
    let over = world.get_resource::<EditorState>().is_some_and(|state| state.viewport_hovered);
    let perspective = world.get_resource::<ViewportSettings>().is_none_or(|settings| !settings.view.is_ortho());
    let put_at = world.resource::<TimelineView>().put_at.filter(|_| perspective);
    let moved = put_at.zip(editor_camera(world)).is_some_and(|(put, (_, now, _))| {
        put.translation.distance(now.translation) > 1e-4 || put.rotation.angle_between(now.rotation) > 1e-4
    });
    if (flies && over || moved) && world.resource::<TimelineView>().through.is_some() {
        world.resource_mut::<TimelineView>().look_through = false;
        fly_on_from_here(world);
        return;
    }
    if !(open && perspective && world.resource::<TimelineView>().look_through) {
        put_back(world);
        return;
    }
    let Some((camera, at, projection)) = editor_camera(world) else { return };
    let own = match &world.resource::<TimelineView>().kept {
        Some(kept) => (kept.at, fov_of(&kept.projection)),
        None => (at, fov_of(&projection)),
    };
    let Some(fov) = own.1 else { return put_back(world) };
    let pixels = world.get_resource::<EditorState>().map_or(UVec2::ZERO, |state| state.viewport_pixels);
    let screen = if pixels.min_element() == 0 { 16.0 / 9.0 } else { pixels.x as f32 / pixels.y as f32 };
    let Some((name, shown)) = cut_view(world, CameraView { at: own.0, fov, frame: Vec2::ONE }, screen) else {
        return put_back(world);
    };
    let turn = world.get::<EditorCamera>(camera).cloned().unwrap_or(EditorCamera { yaw: 0.0, pitch: 0.0 });
    let mut view = world.resource_mut::<TimelineView>();
    view.kept.get_or_insert(Kept { at, turn, projection });
    if view.through.as_deref() != Some(name.as_str()) {
        view.through = Some(name);
    }
    if view.frame != shown.frame {
        view.frame = shown.frame;
    }
    if view.put_at != Some(shown.at) {
        view.put_at = Some(shown.at);
    }
    let mut entity = world.entity_mut(camera);
    if entity.get::<Transform>().is_some_and(|now| *now != shown.at) {
        entity.insert((shown.at, EditorCamera::from_transform(&shown.at)));
    }
    if let Some(mut lens) = entity.get_mut::<Projection>() {
        if let Projection::Perspective(lens) = &mut *lens {
            if lens.fov != shown.fov {
                lens.fov = shown.fov;
            }
        }
    }
}

/// The viewport's own view back, where it was before it looked through a cut (in a Top or
/// Front view, kept for when it's back in perspective).
pub fn put_back(world: &mut World) {
    let Some(mut view) = world.get_resource_mut::<TimelineView>() else { return };
    if view.through.is_some() {
        view.through = None;
    }
    if view.frame != Vec2::ONE {
        view.frame = Vec2::ONE;
    }
    if view.put_at.is_some() {
        view.put_at = None;
    }
    let Some(kept) = view.kept.take() else { return };
    let perspective = world.get_resource::<ViewportSettings>().is_none_or(|settings| !settings.view.is_ortho());
    if !perspective {
        if let Some(mut shown) = world.get_resource_mut::<ShownView>() {
            shown.perspective_pose = Some(kept.at);
        }
        return;
    }
    let Some((camera, _, _)) = editor_camera(world) else { return };
    world.entity_mut(camera).insert((kept.at, kept.turn, kept.projection));
}

/// Flies on from the cut: the viewport keeps where it is, with its own lens again.
fn fly_on_from_here(world: &mut World) {
    let mut view = world.resource_mut::<TimelineView>();
    (view.through, view.frame, view.put_at) = (None, Vec2::ONE, None);
    let Some(kept) = view.kept.take() else { return };
    let Some((camera, at, _)) = editor_camera(world) else { return };
    world.entity_mut(camera).insert((EditorCamera::from_transform(&at), kept.projection));
}

/// Over the viewport's picture: the letterbox's bars and the sign of the cut it looks
/// through, with an x back to its own view, and the subtitle line. `beside` are signs
/// already at the picture's top left. Gives the x, for a click on it not to select.
pub fn overlay(ui: &egui::Ui, picture: egui::Rect, view: &TimelineView, beside: &[egui::Rect]) -> Option<egui::Rect> {
    let painter = ui.painter().with_clip_rect(picture);
    let frame = view.frame.clamp(Vec2::ZERO, Vec2::ONE);
    let shown = egui::Rect::from_center_size(picture.center(), egui::vec2(picture.width() * frame.x, picture.height() * frame.y));
    if frame != Vec2::ONE {
        let black = egui::Color32::BLACK;
        painter.rect_filled(egui::Rect::from_min_max(picture.min, egui::pos2(picture.right(), shown.top())), 0.0, black);
        painter.rect_filled(egui::Rect::from_min_max(egui::pos2(picture.left(), shown.bottom()), picture.max), 0.0, black);
        painter.rect_filled(egui::Rect::from_min_max(egui::pos2(picture.left(), shown.top()), egui::pos2(shown.left(), shown.bottom())), 0.0, black);
        painter.rect_filled(egui::Rect::from_min_max(egui::pos2(shown.right(), shown.top()), egui::pos2(picture.right(), shown.bottom())), 0.0, black);
    }
    if let Some(line) = view.line() {
        let words = painter.layout(line.to_owned(), egui::FontId::proportional(17.0), egui::Color32::WHITE, shown.width() * 0.8);
        let room = egui::vec2(10.0, 5.0);
        let size = words.size() + room * 2.0;
        let at = egui::pos2(shown.center().x - size.x / 2.0, shown.bottom() - size.y - shown.height() * 0.06);
        let back = egui::Rect::from_min_size(at, size);
        painter.rect_filled(back, 4.0, egui::Color32::from_black_alpha(170));
        painter.galley(back.min + room, words, egui::Color32::WHITE);
    }
    let name = view.through()?;
    let format = |font_id, color| egui::TextFormat { font_id, color, valign: egui::Align::Center, ..Default::default() };
    let mut text = egui::text::LayoutJob::default();
    text.append(icons::VIDEO_CAMERA, 0.0, format(egui::FontId::proportional(14.0), theme::ACCENT));
    text.append(name, 6.0, format(theme::bold(13.0), theme::TEXT));
    text.append("camera cut", 6.0, format(egui::FontId::proportional(13.0), theme::TEXT_DIM));
    let words = painter.layout_job(text);
    let room = egui::vec2(10.0, 5.0);
    let close = 20.0;
    let size = words.size() + room * 2.0 + egui::vec2(close, 0.0);
    let mut sign = egui::Rect::from_min_size(picture.left_top() + egui::vec2(10.0, 10.0), size);
    for beside in beside {
        if beside.expand(4.0).intersects(sign) {
            sign = sign.translate(egui::vec2(0.0, beside.bottom() + 6.0 - sign.top()));
        }
    }
    painter.rect(sign, 6.0, theme::BG_BAR, egui::Stroke::new(1.0_f32, theme::ACCENT), egui::StrokeKind::Inside);
    painter.galley(sign.min + room, words, theme::TEXT);
    let x = egui::Rect::from_min_max(egui::pos2(sign.right() - close - 6.0, sign.top()), sign.max);
    let hovered = ui.ctx().pointer_hover_pos().is_some_and(|at| x.contains(at));
    if hovered {
        painter.rect_filled(x.shrink(3.0), 4.0, theme::BG_HOVER);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        egui::show_tooltip_at_pointer(ui.ctx(), ui.layer_id(), egui::Id::new("timeline cut back"), |ui| {
            ui.label("Back to the viewport's own view (the eye on the Timeline's Camera Cuts track looks through again)")
        });
    }
    painter.text(x.center(), egui::Align2::CENTER_CENTER, icons::X, egui::FontId::proportional(13.0), if hovered { theme::TEXT } else { theme::TEXT_DIM });
    Some(x)
}

#[cfg(test)]
mod tests {
    use nos_engine::{
        anim::sequence::{CameraCut, Sequence, SubtitleKey},
        cctv::SecurityCamera,
        level::{spawn_object, LevelObjectData, ObjectKind},
        testing::test_app,
    };

    use super::*;

    const OWN: Vec3 = Vec3::new(0.0, 6.0, 16.0);

    /// An editor with the Timeline open on a sequence that cuts to a Camera at 1 s, held to
    /// 2.39 (a letterbox), and has a line from 0.5 s: its camera and the Camera.
    fn editor() -> (App, Entity, Entity) {
        let mut app = test_app(60.0);
        app.init_resource::<EditorState>()
            .init_resource::<ViewportSettings>()
            .init_resource::<ShownView>()
            .init_resource::<TimelineView>()
            .init_resource::<EditorLayout>()
            .add_systems(Update, show_timeline_view);
        app.world_mut().resource_mut::<EditorLayout>().open(EditorTab::Timeline);
        app.world_mut().resource_mut::<EditorState>().viewport_pixels = UVec2::new(1600, 900);
        let lens = Projection::Perspective(PerspectiveProjection { fov: 1.0, ..default() });
        let at = Transform::from_translation(OWN);
        let camera = app.world_mut().spawn((at, EditorCamera::from_transform(&at), lens)).id();
        let held = SecurityCamera { fov: 40.0, letterbox: true, aspect_ratio: 2.39, ..default() };
        let shot = LevelObjectData::new("Shot", Transform::from_xyz(3.0, 2.0, 1.0), ObjectKind::Camera(held));
        let shot = spawn_object(app.world_mut(), &shot);
        let sequence = Sequence {
            camera_cuts: vec![CameraCut { time: 1.0, camera: "Shot".into(), blend: 0.0 }],
            subtitles: vec![SubtitleKey { time: 0.5, text: "Who's there?".into(), seconds: 2.0 }],
            ..default()
        };
        app.world_mut().insert_resource(ActiveSequence { sequence, ..default() });
        (app, camera, shot)
    }

    fn at(app: &App, camera: Entity) -> Vec3 {
        app.world().get::<Transform>(camera).unwrap().translation
    }

    fn fov(app: &App, camera: Entity) -> f32 {
        fov_of(app.world().get::<Projection>(camera).unwrap()).unwrap()
    }

    fn time(app: &mut App, seconds: f32) {
        app.world_mut().resource_mut::<ActiveSequence>().time = seconds;
        app.update();
    }

    #[test]
    fn the_viewport_looks_through_the_cut_at_the_playhead_and_goes_back() {
        let (mut app, camera, _) = editor();
        time(&mut app, 0.6);
        assert_eq!(at(&app, camera), OWN, "before the first cut: its own view");
        assert_eq!(app.world().resource::<TimelineView>().line(), Some("Who's there?"));
        time(&mut app, 1.5);
        assert_eq!(at(&app, camera), Vec3::new(3.0, 2.0, 1.0), "through the Camera");
        assert!((fov(&app, camera) - 40f32.to_radians()).abs() < 1e-4, "with its field of view");
        let view = app.world().resource::<TimelineView>();
        assert_eq!(view.through(), Some("Shot"));
        assert!((view.frame.y - (16.0 / 9.0) / 2.39).abs() < 1e-3 && view.frame.x == 1.0, "bars above and below: {:?}", view.frame);
        time(&mut app, 2.6);
        assert_eq!(app.world().resource::<TimelineView>().line(), None, "the line's over");

        // Its eye off: back where it was, with its own lens.
        app.world_mut().resource_mut::<TimelineView>().look_through = false;
        app.update();
        assert_eq!((at(&app, camera), fov(&app, camera)), (OWN, 1.0));
        assert_eq!(app.world().resource::<TimelineView>().frame, Vec2::ONE);
        app.world_mut().resource_mut::<TimelineView>().look_through = true;
        app.update();
        assert_eq!(at(&app, camera), Vec3::new(3.0, 2.0, 1.0), "on again");

        // The tab closed (or Play starting): its own view again.
        put_back(app.world_mut());
        assert_eq!((at(&app, camera), fov(&app, camera)), (OWN, 1.0));
    }

    #[test]
    fn flying_the_viewport_flies_on_from_the_cut() {
        let (mut app, camera, shot) = editor();
        time(&mut app, 1.5);
        app.world_mut().get_mut::<Transform>(shot).unwrap().translation = Vec3::new(4.0, 2.0, 1.0);
        app.update();
        assert_eq!(at(&app, camera), Vec3::new(4.0, 2.0, 1.0), "following the Camera as it's moved");
        app.world_mut().resource_mut::<EditorState>().viewport_hovered = true;
        let press = bevy::input::mouse::MouseButtonInput { button: MouseButton::Right, state: bevy::input::ButtonState::Pressed, window: Entity::PLACEHOLDER };
        app.world_mut().send_event(press);
        app.update();
        let view = app.world().resource::<TimelineView>();
        assert!(!view.look_through && view.through().is_none());
        assert_eq!((at(&app, camera), fov(&app, camera)), (Vec3::new(4.0, 2.0, 1.0), 1.0), "from there, with its own lens");
    }

    /// Moved by something else (F, Focus Selected), the viewport lets go of the cut and
    /// stays where it was moved to, as Unreal's ends its lock.
    #[test]
    fn the_viewport_moved_by_focus_lets_go_of_the_cut() {
        let (mut app, camera, _) = editor();
        time(&mut app, 1.5);
        app.update();
        assert!(app.world().resource::<TimelineView>().through().is_some());
        let focused = Transform::from_xyz(9.0, 3.0, 9.0).looking_at(Vec3::ZERO, Vec3::Y);
        app.world_mut().entity_mut(camera).insert(focused);
        app.update();
        let view = app.world().resource::<TimelineView>();
        assert!(!view.look_through && view.through().is_none());
        assert_eq!((at(&app, camera), fov(&app, camera)), (Vec3::new(9.0, 3.0, 9.0), 1.0), "where it was moved, with its own lens");
        time(&mut app, 2.0);
        app.update();
        assert_eq!(at(&app, camera), Vec3::new(9.0, 3.0, 9.0), "the playhead moved doesn't take it back");
    }
}
