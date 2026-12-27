//! The view the player sees through: their own (the player camera at their eyes,
//! or on its arm), or another object's for a while, a placed Camera's with its
//! field of view, blended from one to the other over a time. Like Unreal's
//! `APlayerController::SetViewTargetWithBlend` and the player camera manager's
//! blends between what the player sees through (rule 14).
//!
//! - Game code sets it (`camera.see_through`); a sequence's camera cuts set it
//!   too ([`super::sequences`]). The player camera is moved there each frame, after
//!   the player's own view is worked out, so what hears and draws from the player
//!   camera (sounds, the picture) follows it.
//! - A placed Camera that holds its aspect ratio (Properties > Camera > Letterbox,
//!   Aspect ratio) has black bars over the screen where it's wider or taller than
//!   that, a film's letterbox, coming and going with the blend. Drawn over the 3D
//!   picture, under every widget the game puts on the screen, so its subtitles can be
//!   on them. Unreal: `UCameraComponent::bConstrainAspectRatio`.
//! - Over when play stops, the player's own view and field of view back.

use bevy::{ecs::entity_disabling::Disabled, prelude::*};

use super::{group::CameraGroup, looking::world_transform, PlaySet, StopSet};
use crate::{
    cctv::SecurityCamera,
    level::{LevelObject, ObjectKind},
    player::PlayerCamera,
    render::{NosRenderTarget, NosScreenCamera},
    widget::Ease,
    EngineMode,
};

pub(super) fn build(app: &mut App) {
    app.init_resource::<SeenThrough>()
        .init_resource::<Letterbox>()
        .add_systems(Update, (show_seen_through, draw_letterbox).chain().in_set(PlaySet::Camera).after(crate::player::player_camera))
        .add_systems(OnExit(EngineMode::Playing), back_to_own_view.in_set(StopSet::Cleanup))
        .add_systems(crate::level::opening::LevelClosedInPlay, back_to_own_view);
}

/// What the player sees through, and the blend into it.
#[derive(Resource, Default)]
pub(crate) struct SeenThrough {
    /// The object the view is from; none: the player's own.
    target: Option<Entity>,
    blend: Option<Blend>,
    /// The player camera's own field of view, kept while it shows another.
    own_fov: Option<f32>,
}

/// A blend from the view shown as it began to the object seen through.
struct Blend {
    from: CameraView,
    seconds: f32,
    elapsed: f32,
    ease: Ease,
}

/// A view of the level: where from, its field of view (radians, top to bottom), and
/// how much of the screen its picture takes, across and down (1, 1: all of it; less:
/// a letterbox's black bars round it). What the player sees through, and what a tool
/// shows of a sequence's camera cut ([`crate::anim::sequence::cut_view`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraView {
    pub at: Transform,
    pub fov: f32,
    pub frame: Vec2,
}

impl CameraView {
    /// The view `t` of the way (0 to 1) from this one to `to`.
    pub fn mix(self, to: CameraView, t: f32) -> CameraView {
        CameraView {
            at: Transform {
                translation: self.at.translation.lerp(to.at.translation, t),
                rotation: self.at.rotation.slerp(to.at.rotation, t),
                scale: Vec3::ONE,
            },
            fov: self.fov + (to.fov - self.fov) * t,
            frame: self.frame.lerp(to.frame, t),
        }
    }
}

/// How much of the screen the picture takes now, across and down, 0 to 1: the
/// rest is black bars (a letterbox). 1, 1 when there are none.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub(crate) struct Letterbox {
    pub visible: Vec2,
}

impl Default for Letterbox {
    fn default() -> Self {
        Self { visible: Vec2::ONE }
    }
}

/// How much of a screen of `screen` width over height a picture of `aspect` takes,
/// across and down; all of it for none.
fn frame_of(aspect: Option<f32>, screen: f32) -> Vec2 {
    match aspect {
        Some(aspect) if screen > 0.0 => Vec2::new((aspect / screen).min(1.0), (screen / aspect).min(1.0)),
        _ => Vec2::ONE,
    }
}

/// The screen's width over its height: where the picture is shown, else 16:9.
fn screen_aspect(world: &World) -> f32 {
    let size = world.get_resource::<NosRenderTarget>().map_or(UVec2::new(16, 9), |target| target.shown_at);
    if size.y == 0 { 16.0 / 9.0 } else { size.x as f32 / size.y as f32 }
}

/// The view from `object`, if it's there: a placed Camera's with its own field of
/// view and aspect ratio, any other with `fov` and the whole screen.
pub(crate) fn view_from(world: &World, object: Entity, fov: f32, screen: f32) -> Option<CameraView> {
    let there = world.get_entity(object).is_ok_and(|e| !e.contains::<Disabled>());
    if !there {
        return None;
    }
    let at = world_transform(world, object).with_scale(Vec3::ONE);
    let camera = match world.get::<LevelObject>(object) {
        Some(LevelObject(ObjectKind::Camera(camera))) => Some(camera),
        _ => None,
    };
    let fov = camera.map_or(fov, |camera: &SecurityCamera| camera.fov.clamp(1.0, 170.0).to_radians());
    let aspect = camera.and_then(SecurityCamera::held_aspect_ratio);
    Some(CameraView { at, fov, frame: frame_of(aspect, screen) })
}

fn player_camera(world: &mut World) -> Option<Entity> {
    let mut cameras = world.query_filtered::<Entity, With<PlayerCamera>>();
    cameras.iter(world).next()
}

fn fov_of(world: &World, camera: Entity) -> Option<f32> {
    match world.get::<Projection>(camera)? {
        Projection::Perspective(lens) => Some(lens.fov),
        _ => None,
    }
}

fn set_fov(world: &mut World, camera: Entity, fov: f32) {
    if let Some(mut projection) = world.get_mut::<Projection>(camera) {
        if let Projection::Perspective(lens) = &mut *projection {
            if lens.fov != fov {
                lens.fov = fov;
            }
        }
    }
}

/// Shows the view from `target` (none: the player's own) from now, blending into it
/// from what's shown over `seconds` with `ease`; at once for 0. Nothing changes if
/// it's seen through already.
pub(crate) fn see_through(world: &mut World, target: Option<Entity>, seconds: f32, ease: Ease) {
    if world.resource::<SeenThrough>().target == target {
        return;
    }
    let shown = player_camera(world).and_then(|camera| {
        let at = *world.get::<Transform>(camera)?;
        Some(CameraView { at, fov: fov_of(world, camera)?, frame: world.resource::<Letterbox>().visible })
    });
    let seconds = if seconds.is_finite() { seconds.max(0.0) } else { 0.0 };
    let mut view = world.resource_mut::<SeenThrough>();
    view.target = target;
    view.blend = shown.filter(|_| seconds > 0.0).map(|from| Blend { from, seconds, elapsed: 0.0, ease });
}

/// The object the player sees through; none for their own view.
pub(crate) fn seen_through(world: &World) -> Option<Entity> {
    world.resource::<SeenThrough>().target
}

/// Moves the player camera to the object seen through, after the player's own view was put
/// there this frame.
fn show_seen_through(world: &mut World) {
    {
        let view = world.resource::<SeenThrough>();
        if view.target.is_none() && view.blend.is_none() && view.own_fov.is_none() {
            return;
        }
    }
    let Some(camera) = player_camera(world) else { return };
    let dt = world.resource::<Time>().delta_secs();
    let screen = screen_aspect(world);
    let Some(fov_now) = fov_of(world, camera) else { return };
    let own_fov = *world.resource_mut::<SeenThrough>().own_fov.get_or_insert(fov_now);
    let own = CameraView { at: world.get::<Transform>(camera).copied().unwrap_or_default(), fov: own_fov, frame: Vec2::ONE };
    let target = world.resource::<SeenThrough>().target;
    let to = match target.map(|target| view_from(world, target, own_fov, screen)) {
        Some(Some(view)) => view,
        Some(None) => {
            // Gone: back to the player's own, from where it is.
            world.resource_mut::<SeenThrough>().target = None;
            own
        }
        None => own,
    };
    let mut state = world.resource_mut::<SeenThrough>();
    let shown = match &mut state.blend {
        Some(blend) => {
            blend.elapsed += dt;
            let along = if blend.seconds > 0.0 { blend.elapsed / blend.seconds } else { 1.0 };
            let shown = blend.from.mix(to, blend.ease.apply(along));
            if along >= 1.0 {
                state.blend = None;
            }
            shown
        }
        None => to,
    };
    let back_home = state.target.is_none() && state.blend.is_none();
    if back_home {
        state.own_fov = None;
    }
    if let Some(mut transform) = world.get_mut::<Transform>(camera) {
        if *transform != shown.at {
            *transform = shown.at;
        }
    }
    set_fov(world, camera, if back_home { own_fov } else { shown.fov });
    let mut letterbox = world.resource_mut::<Letterbox>();
    if letterbox.visible != shown.frame {
        letterbox.visible = shown.frame;
    }
}

/// One of the black bars of the letterbox, on the screen: top, bottom, left, right.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
struct LetterboxBar(u8);

/// Puts black bars where the picture doesn't take the screen ([`Letterbox`]); none
/// when it takes all of it.
fn draw_letterbox(world: &mut World) {
    let visible = world.resource::<Letterbox>().visible;
    let mut bars = world.query::<(Entity, &LetterboxBar)>();
    let mut bars: Vec<(Entity, u8)> = bars.iter(world).map(|(e, bar)| (e, bar.0)).collect();
    if visible == Vec2::ONE {
        for (bar, _) in bars {
            world.despawn(bar);
        }
        return;
    }
    if bars.is_empty() {
        let mut screens = world.query_filtered::<Entity, With<NosScreenCamera>>();
        let Some(screen) = screens.iter(world).next() else { return };
        for side in 0..4 {
            let bar = (
                Name::new("Letterbox Bar"),
                LetterboxBar(side),
                Node { position_type: PositionType::Absolute, ..default() },
                BackgroundColor(Color::BLACK),
                UiTargetCamera(screen),
                // Over the 3D picture (`i32::MIN`), under the game's widgets.
                GlobalZIndex(i32::MIN + 1),
                Pickable::IGNORE,
            );
            bars.push((world.spawn(bar).id(), side));
        }
    }
    let across = (1.0 - visible.x.clamp(0.0, 1.0)) * 50.0;
    let down = (1.0 - visible.y.clamp(0.0, 1.0)) * 50.0;
    for (bar, side) in bars {
        let mut node = Node { position_type: PositionType::Absolute, ..default() };
        match side {
            0 | 1 => {
                (node.width, node.height, node.left) = (Val::Percent(100.0), Val::Percent(down), Val::Px(0.0));
                if side == 0 { node.top = Val::Px(0.0) } else { node.bottom = Val::Px(0.0) }
            }
            _ => {
                (node.width, node.height, node.top) = (Val::Percent(across), Val::Percent(100.0), Val::Px(0.0));
                if side == 2 { node.left = Val::Px(0.0) } else { node.right = Val::Px(0.0) }
            }
        }
        if let Some(mut was) = world.get_mut::<Node>(bar) {
            if *was != node {
                *was = node;
            }
        }
    }
}

/// As play stops: the player's own view, field of view and no bars.
fn back_to_own_view(world: &mut World) {
    let own_fov = std::mem::take(&mut *world.resource_mut::<SeenThrough>()).own_fov;
    if let (Some(fov), Some(camera)) = (own_fov, player_camera(world)) {
        set_fov(world, camera, fov);
    }
    *world.resource_mut::<Letterbox>() = Letterbox::default();
    draw_letterbox(world);
}

impl CameraGroup<'_, '_> {
    /// Has the player see through `object` from now (none: their own view again),
    /// blending from what they see now over `seconds` with `ease` (0: a cut). A placed
    /// Camera is seen through with its own field of view and, if it holds its aspect
    /// ratio (Properties > Camera > Letterbox), black bars where the
    /// screen is wider or taller (a letterbox); any other object as it faces, with the
    /// player's field of view. It follows the object as it moves; if the object goes,
    /// the player's own view is back. The player still moves and looks as their input
    /// says (a game turns that off itself in a cutscene). Nothing if it's the view
    /// already. Until play stops. Unreal: `APlayerController::SetViewTargetWithBlend`
    /// (`VTBlend_Linear`, `EaseIn`, `EaseOut`, `EaseInOut`).
    pub fn see_through(self, object: Option<Entity>, seconds: f32, ease: Ease) {
        see_through(self.ctx.ecs, object, seconds, ease);
    }

    /// The object the player sees through (`see_through`, a sequence's camera cut);
    /// none for their own view. Unreal: `APlayerController::GetViewTarget` (which gives
    /// the pawn for its own).
    pub fn seen_through(self) -> Option<Entity> {
        seen_through(self.ctx.ecs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        actor::ActorContext,
        character::Character,
        level::{spawn_object, LevelObjectData},
        testing::{floor, player_camera as camera_bundle, run, stop, test_app},
    };

    /// A player standing at the origin with its camera: the camera and the player's own view.
    fn app() -> (App, Entity, Transform) {
        let mut app = test_app(10.0);
        spawn_object(app.world_mut(), &floor());
        let player = spawn_object(app.world_mut(), &LevelObjectData::new("Player", Transform::IDENTITY, ObjectKind::Player));
        let camera = app.world_mut().spawn(camera_bundle()).id();
        run(&mut app, 0.2);
        let eyes = Vec3::Y * app.world().get::<Character>(player).unwrap().eye_height;
        (app, camera, Transform::from_translation(eyes))
    }

    fn camera_object(app: &mut App, at: Transform, held: Option<f32>) -> Entity {
        let camera = SecurityCamera { fov: 40.0, letterbox: held.is_some(), aspect_ratio: held.unwrap_or(2.39), ..default() };
        spawn_object(app.world_mut(), &LevelObjectData::new("Shot", at, ObjectKind::Camera(camera)))
    }

    fn shown(app: &App, camera: Entity) -> (Transform, f32) {
        (*app.world().get::<Transform>(camera).unwrap(), fov_of(app.world(), camera).unwrap())
    }

    fn near(a: Transform, b: Transform) -> bool {
        a.translation.abs_diff_eq(b.translation, 1e-3) && a.rotation.abs_diff_eq(b.rotation, 1e-3)
    }

    fn set(app: &mut App, to: Option<Entity>, seconds: f32, ease: Ease) {
        let me = app.world_mut().spawn_empty().id();
        ActorContext { ecs: app.world_mut(), entity: me }.camera().see_through(to, seconds, ease);
    }

    #[test]
    fn the_view_cuts_and_blends_to_a_camera_and_back() {
        let (mut app, camera, own) = app();
        let shot_at = Transform::from_xyz(4.0, 3.0, 0.0).looking_at(Vec3::ZERO, Vec3::Y);
        let shot = camera_object(&mut app, shot_at, None);
        app.update();
        assert!(near(shown(&app, camera).0, own) && shown(&app, camera).1 == 60f32.to_radians(), "its own");

        set(&mut app, Some(shot), 0.0, Ease::Linear);
        app.update();
        let (at, fov) = shown(&app, camera);
        assert!(near(at, shot_at), "{at:?}");
        assert!((fov - 40f32.to_radians()).abs() < 1e-5, "the camera's own field of view");
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: shot };
        assert_eq!(ctx.camera().seen_through(), Some(shot));
        set(&mut app, Some(shot), 5.0, Ease::Linear);
        app.update();
        assert!(near(shown(&app, camera).0, shot_at), "seen through already: nothing changes");

        // Back over a second, linearly: half way after half of it.
        set(&mut app, None, 1.0, Ease::Linear);
        for _ in 0..5 {
            app.update();
        }
        let (at, fov) = shown(&app, camera);
        let half = (shot_at.translation + own.translation) / 2.0;
        assert!(at.translation.abs_diff_eq(half, 1e-3), "{at:?}");
        assert!((fov - 50f32.to_radians()).abs() < 1e-4, "{}", fov.to_degrees());
        run(&mut app, 0.6);
        let (at, fov) = shown(&app, camera);
        assert!(near(at, own) && fov == 60f32.to_radians(), "home, its own lens back: {at:?}");
        let mut ctx = ActorContext { ecs: app.world_mut(), entity: shot };
        assert_eq!(ctx.camera().seen_through(), None);
    }

    #[test]
    fn a_camera_holding_its_aspect_ratio_has_bars_that_come_with_the_blend() {
        let (mut app, camera, _) = app();
        let wide = camera_object(&mut app, Transform::from_xyz(0.0, 2.0, 5.0), Some(2.4));
        let plain = camera_object(&mut app, Transform::from_xyz(0.0, 2.0, 5.0), None);
        app.update();
        let bars = |app: &App| app.world().resource::<Letterbox>().visible;

        // 16:9 (no picture shown in a test) held to 2.4: 0.74 of its height.
        set(&mut app, Some(wide), 1.0, Ease::Linear);
        for _ in 0..5 {
            app.update();
        }
        let full = 16.0 / 9.0 / 2.4;
        assert!((bars(&app).y - (1.0 + full) / 2.0).abs() < 1e-3 && bars(&app).x == 1.0, "half way: {:?}", bars(&app));
        run(&mut app, 0.6);
        assert!((bars(&app).y - full).abs() < 1e-4, "{:?}", bars(&app));

        set(&mut app, Some(plain), 0.0, Ease::Linear);
        app.update();
        assert_eq!(bars(&app), Vec2::ONE, "one that doesn't hold it");
        assert_eq!(frame_of(Some(1.0), 2.0), Vec2::new(0.5, 1.0), "bars at the sides of a wider screen");

        set(&mut app, Some(wide), 0.0, Ease::Linear);
        app.update();
        stop(&mut app);
        assert_eq!(bars(&app), Vec2::ONE, "none after play");
        assert_eq!(fov_of(app.world(), camera), Some(60f32.to_radians()));
        assert_eq!(seen_through(app.world()), None);
    }

    #[test]
    fn an_object_seen_through_that_goes_gives_the_player_their_own_view() {
        let (mut app, camera, own) = app();
        let thing = spawn_object(app.world_mut(), &LevelObjectData::new("Thing", Transform::from_xyz(0.0, 9.0, 0.0), ObjectKind::Empty));
        app.update();
        set(&mut app, Some(thing), 0.0, Ease::InOut);
        app.update();
        let (at, fov) = shown(&app, camera);
        assert!(near(at, Transform::from_xyz(0.0, 9.0, 0.0)) && fov == 60f32.to_radians(), "any object, with the player's lens");
        app.world_mut().despawn(thing);
        app.update();
        assert_eq!(seen_through(app.world()), None);
        assert!(near(shown(&app, camera).0, own));
    }
}
