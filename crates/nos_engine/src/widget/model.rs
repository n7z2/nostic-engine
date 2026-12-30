//! 3D models shown in widgets ([`ElementKind::Model`](super::ElementKind::Model)):
//! each is a small scene of its own, the model, its light and its camera, drawn
//! into a picture the element shows. Unreal: a scene capture's render target in a
//! UMG image, its lighting channels and show flags set by hand.
//!
//! What's shown, how it's turned and how it's lit is the element's [`ModelView`],
//! changed by game code (`widgets.set_model`, `set_model_turn`...) and, where it's
//! allowed, by the mouse. The scene ([`Stage`]) is made from it, and goes with the
//! element. A tool can look at a model the same way, with a camera of its own ([`look`]).
//!
//! Nothing passes between it and the level: it's on a render layer no other camera
//! draws, its materials are copies with a light of their own ([`OwnLight`]), its
//! camera has none of the level's effects, and its parts are [`Effect`]s, which
//! physics, bounds, picking and the Scene list leave out.
//!
//! It's drawn only when something in it changed while it's seen. A picture is
//! shown once it's complete: a model still loading, or one whose shaders are being
//! compiled, isn't there yet, and one shown larger or smaller has its old picture
//! until the new one is ready.

pub mod look;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use bevy::{
    asset::{load_internal_asset, weak_handle, AssetLoadFailedEvent, LoadState, UntypedAssetLoadFailedEvent},
    core_pipeline::tonemapping::Tonemapping,
    gltf::{Gltf, GltfAssetLabel, GltfMaterialName},
    log::warn_once,
    math::{Affine3A, Vec3A},
    pbr::{check_entities_needing_specialization, wireframe::NoWireframe, ClusterConfig, NotShadowCaster, NotShadowReceiver},
    prelude::*,
    render::{
        camera::RenderTarget,
        mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
        primitives::Aabb,
        render_resource::{AsBindGroup, BlendState, PipelineCache, RenderPipelineDescriptor, ShaderRef},
        view::{NoFrustumCulling, RenderLayers},
        Render, RenderApp, RenderSet,
    },
    transform::TransformSystem,
    ui::{CalculatedClip, ComputedNode, UiMaterial, UiMaterialKey, UiSystem},
};

use super::{
    element::{CameraRoot, ElementOf, PanelRoot},
    WidgetElement, WidgetPart,
};
use crate::{
    anim::{AnimatedModel, AnimationLibrary},
    material::{MaterialAsset, MaterialFiles},
    pause::FrameClock,
    render::{
        add_tangents, camera_picture, from_standard, linear_rgb, post_process_volume::IgnorePostProcessVolumes, NosMaterial, NosRenderTarget,
        NosScreenCamera, OwnLight,
    },
    shadows::Effect,
};

pub(super) fn build(app: &mut App) {
    app.init_resource::<PipelinesWaiting>().add_systems(PostUpdate, look::pose_looks.before(bevy::app::Animation)).add_systems(
        PostUpdate,
        (
            move_on,
            build_stages,
            change_clips,
            dress_stages,
            dress_slots.run_if(resource_exists::<Assets<MaterialAsset>>),
            look::play_particles.run_if(look::particles_to_play),
            look::look_at_models.run_if(look::looks_to_do),
            look_effects,
            draw_stages,
        )
            .chain()
            .run_if(any_with_component::<ModelView>)
            .after(UiSystem::Layout)
            // A part that's seen in the frame it gets its material is known to have one.
            .before(check_entities_needing_specialization::<NosMaterial>)
            .before(TransformSystem::TransformPropagate),
    );
}

/// What shows the pictures, for an app that draws.
pub(crate) struct ModelPicturePlugin;

const PICTURE_SHADER: Handle<Shader> = weak_handle!("3f9d6a52-71c8-4e0b-9a5d-c20e84b7f316");

impl Plugin for ModelPicturePlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(app, PICTURE_SHADER, "model_picture.wgsl", Shader::from_wgsl);
        app.add_plugins(UiMaterialPlugin::<ModelPicture>::default()).init_resource::<PipelinesWaiting>();
        let waiting = app.world().resource::<PipelinesWaiting>().clone();
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render.insert_resource(waiting).add_systems(Render, tell_waiting.in_set(RenderSet::Cleanup));
        }
    }
}

/// Whether shaders are still being compiled: what's drawn with them is missing
/// from the pictures until they're done.
#[derive(Resource, Clone, Default)]
struct PipelinesWaiting(Arc<AtomicBool>);

fn tell_waiting(pipelines: Res<PipelineCache>, waiting: Res<PipelinesWaiting>) {
    waiting.0.store(pipelines.waiting_pipelines().next().is_some(), Ordering::Relaxed);
}

/// A picture with see-through parts, drawn over nothing.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub(crate) struct ModelPicture {
    #[uniform(0)]
    opacity: Vec4,
    #[texture(1)]
    #[sampler(2)]
    picture: Handle<Image>,
}

impl UiMaterial for ModelPicture {
    fn fragment_shader() -> ShaderRef {
        PICTURE_SHADER.into()
    }

    /// Its colours are already times their alpha; what glows has none and is added.
    fn specialize(descriptor: &mut RenderPipelineDescriptor, _: UiMaterialKey<Self>) {
        for target in descriptor.fragment.iter_mut().flat_map(|f| &mut f.targets).flatten() {
            target.blend = Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        }
    }
}

// ---------------------------------------------------------------------------
// What's shown and how
// ---------------------------------------------------------------------------

/// How far a model can be zoomed at all, whatever its limits.
const ZOOMS: [f32; 2] = [0.05, 20.0];
/// The narrowest and widest lens, in degrees.
const LENSES: [f32; 2] = [1.0, 120.0];

/// What a Model element shows and how, on the element.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct ModelView {
    /// A model in `assets/`; nothing for "".
    pub model: String,
    /// One of its animation clips, looping; at rest for "".
    pub animation: String,
    /// Degrees: yaw (to the right), pitch (its top towards the viewer) and roll.
    pub turn: Vec3,
    /// Degrees of yaw per second.
    pub spin: f32,
    /// 1: all of it fits, however it's turned.
    pub zoom: f32,
    /// Where it's seen from: degrees around it to the right, degrees above it.
    pub seen_from: [f32; 2],
    /// Degrees the element's shorter side sees.
    pub lens: f32,
    /// The way its light shines, as seen: x to the right, y up, z to the viewer.
    pub light_direction: Vec3,
    pub light_colour: Color,
    pub light_strength: f32,
    /// How strong the light from all around is, in the light's colour.
    pub ambient: f32,
    /// The least and most pitch, and zoom.
    pub pitch_limits: [f32; 2],
    pub zoom_limits: [f32; 2],
}

impl Default for ModelView {
    fn default() -> Self {
        Self {
            model: String::new(),
            animation: String::new(),
            turn: Vec3::ZERO,
            spin: 0.0,
            zoom: 1.0,
            // As models are pictured in the editor.
            seen_from: [30.0, 22.0],
            lens: 28.0,
            light_direction: Vec3::new(0.5, -0.75, -0.6),
            light_colour: Color::WHITE,
            light_strength: 0.9,
            ambient: 0.35,
            pitch_limits: [-90.0, 90.0],
            zoom_limits: [0.5, 3.0],
        }
    }
}

/// `degrees` from -180 up to 180.
fn wrapped(degrees: f32) -> f32 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

impl ModelView {
    /// Everything within its limits.
    fn keep_in_limits(&mut self) {
        let [low, high] = self.pitch_limits;
        self.turn = Vec3::new(wrapped(self.turn.x), self.turn.y.clamp(low, high), wrapped(self.turn.z));
        let [low, high] = self.zoom_limits;
        self.zoom = self.zoom.clamp(low, high);
    }

    /// Dragged by `by`, in shares of the element's shorter side: across it all is
    /// half a turn. What's in front follows the mouse.
    pub(super) fn drag(&mut self, by: Vec2) {
        self.turn += Vec3::new(by.x, by.y, 0.0) * 180.0;
        self.keep_in_limits();
    }

    /// Zoomed by the wheel: a tenth for each of its `lines`.
    pub(super) fn wheel(&mut self, lines: f32) {
        self.zoom *= 1.1f32.powf(lines);
        self.keep_in_limits();
    }

    /// The way the camera looks.
    fn camera_turn(&self) -> Quat {
        let [around, above] = self.seen_from;
        Quat::from_euler(EulerRot::YXZ, around.to_radians(), -above.to_radians(), 0.0)
    }

    /// The model's: spun about its own upright axis, then tipped about the
    /// viewer's level one, so "towards the viewer" holds however it's spun.
    fn model_turn(&self) -> Quat {
        let [yaw, pitch, roll] = self.turn.to_array().map(f32::to_radians);
        Quat::from_axis_angle(self.camera_turn() * Vec3::X, pitch) * Quat::from_rotation_y(yaw) * Quat::from_rotation_z(roll)
    }

    /// The camera on a ball of `radius` around nothing, in a picture `aspect`
    /// times as wide as high: the ball fills its shorter side at zoom 1. Zooming
    /// narrows what it sees and leaves it where it is, so it never goes into it.
    fn camera(&self, radius: f32, aspect: f32) -> (Transform, PerspectiveProjection) {
        let half = (self.lens / 2.0).to_radians();
        let away = radius / half.sin();
        let turn = self.camera_turn();
        let up = half.tan() / self.zoom / aspect.min(1.0);
        let lens = PerspectiveProjection {
            fov: 2.0 * up.atan(),
            aspect_ratio: aspect,
            // A clip may take it far out of its ball at rest.
            near: away * 0.02,
            far: away + radius * 20.0,
        };
        (Transform::from_translation(turn * Vec3::Z * away).with_rotation(turn), lens)
    }

    fn own_light(&self) -> OwnLight {
        let colour = linear_rgb(self.light_colour);
        OwnLight { direction: self.camera_turn() * self.light_direction, colour: colour * self.light_strength, ambient: colour * self.ambient, method: None }
    }
}

/// Changes a Model element's view, kept within its limits; `values` are what was
/// asked for, which have to be numbers.
pub(crate) fn change(world: &mut World, element: Entity, what: &str, values: &[f32], change: impl FnOnce(&mut ModelView)) {
    if !super::element::finite(what, values) {
        return;
    }
    let Some(mut view) = world.get_mut::<ModelView>(element) else {
        if let Some(held) = world.get::<WidgetElement>(element) {
            warn_once!("widgets.{what}: a {} shows no model", held.0.kind.label());
        }
        return;
    };
    change(&mut view);
    let sorted = |[a, b]: [f32; 2]| [a.min(b), a.max(b)];
    view.pitch_limits = sorted(view.pitch_limits);
    view.zoom_limits = sorted(view.zoom_limits).map(|z| z.clamp(ZOOMS[0], ZOOMS[1]));
    view.seen_from = [wrapped(view.seen_from[0]), view.seen_from[1].clamp(-90.0, 90.0)];
    view.lens = view.lens.clamp(LENSES[0], LENSES[1]);
    (view.light_strength, view.ambient) = (view.light_strength.max(0.0), view.ambient.max(0.0));
    view.keep_in_limits();
}

// ---------------------------------------------------------------------------
// The scene
// ---------------------------------------------------------------------------

/// On the node that shows a Model element.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct ModelNode {
    /// The camera whose picture the widget is on.
    pub camera: Entity,
    /// How solid it is, set by `anim.rs`.
    pub opacity: f32,
}

/// The element a [`Stage`] is for.
#[derive(Component, Clone, Copy, Debug)]
#[relationship(relationship_target = StagesOf)]
pub(crate) struct StageFor(Entity);

#[derive(Component, Debug)]
#[relationship_target(relationship = StageFor, linked_spawn)]
pub(crate) struct StagesOf(Vec<Entity>);

/// A model in a scene of its own; its model and camera are its children.
#[derive(Component)]
pub(crate) struct Stage {
    /// What it was made for.
    model: String,
    /// The clip asked for, and whether it was looked for among its file's.
    animation: String,
    looked_for: bool,
    /// Only its own camera draws this one.
    layer: usize,
    /// The model's root, its file, and the camera.
    holder: Entity,
    file: UntypedHandle,
    camera: Entity,
    /// What plays a tool's particle system on it ([`look::ModelLook::particles`]), under
    /// the model's root.
    particles: Option<Entity>,
    /// Another model a tool shows with it, and its root ([`look`]): not in its ball.
    tried: Option<(String, Entity)>,
    /// The moment of a clip a tool has it stand at.
    posing: look::Posing,
    /// Its own copies of the file's materials.
    materials: HashMap<AssetId<StandardMaterial>, Handle<NosMaterial>>,
    /// The material files a tool shows in its slots ([`look::ModelLook::materials`]), by
    /// path.
    files: HashMap<String, StageFile>,
    /// The ball its parts at rest fit in, once all of it is there.
    ball: Option<(Vec3, f32)>,
    /// It can't be shown as it is, which the log was told.
    failed: bool,
    /// Its parts came anew: the next picture is the first of them.
    anew: bool,
    /// What its last picture shows, and how many more frames it's drawn for.
    drawn: Option<(ModelView, Option<look::ModelLook>, UVec2)>,
    frames_left: u32,
    /// Frames shaders have been waited for.
    waited: u32,
    shown: Option<StagePicture>,
    /// Being drawn, to be shown after that.
    next: Option<StagePicture>,
}

#[derive(Clone)]
struct StagePicture {
    image: Handle<Image>,
    material: Handle<ModelPicture>,
    size: UVec2,
    /// How many frames it was drawn in, and how many it has to be.
    frames: u32,
    wait: u32,
}

/// A part of a stage's model with what keeps it there, and where it is at rest.
#[derive(Component)]
struct OnStage(Transform);

/// The first render layer a stage may have: those below are the engine's.
const FIRST_LAYER: usize = 8;
/// After the game's own cameras, so the first of those stays Bevy's first (it
/// draws the sun's shadows), before the screen that shows it.
const STAGE_ORDER: isize = 4;
/// Frames until a change is in the picture: its textures and materials are on the
/// graphics card and any shader it needs is known to be missing.
const FRAMES: u32 = 4;
/// The most frames shaders are waited for: one that never compiles isn't.
const MOST_WAITED: u32 = 600;
/// The most pixels a picture has each way.
const MOST_PIXELS: f32 = 4096.0;

/// Spins models and, while the game is paused, plays their clips on: a menu's go
/// on then, as its widget animations do; those on panels and placed cameras'
/// pictures stand still with the world (see `anim.rs`).
fn move_on(
    clock: FrameClock,
    mut views: Query<(Entity, &mut ModelView, Option<&StagesOf>)>,
    stages: Query<&Stage>,
    libraries: Query<&AnimationLibrary>,
    mut players: Query<&mut AnimationPlayer>,
    clips: Option<Res<Assets<AnimationClip>>>,
    holders: Query<&ElementOf>,
    in_world: Query<(), Or<(With<PanelRoot>, With<CameraRoot>)>>,
) {
    let (seconds, game_seconds) = (clock.seconds(), clock.game_seconds());
    for (element, mut view, staged) in &mut views {
        let root = holders.iter_ancestors(element).last().unwrap_or(element);
        let step = if in_world.contains(root) { game_seconds } else { seconds };
        if view.spin != 0.0 && step != 0.0 {
            view.turn.x = wrapped(view.turn.x + view.spin * step);
        }
        // Bevy moved it on by the game's seconds.
        let left = step - game_seconds;
        let stage = staged.and_then(|s| s.0.first()).and_then(|s| stages.get(*s).ok());
        if left <= 0.0 || view.animation.is_empty() {
            continue;
        }
        let Some(library) = stage.and_then(|s| libraries.get(s.holder).ok()) else { continue };
        let Some(mut player) = library.player.and_then(|p| players.get_mut(p).ok()) else { continue };
        let Some(entry) = library.clips.get(&view.animation) else { continue };
        let length = clips.as_ref().and_then(|c| c.get(&entry.clip)).map_or(0.0, |c| c.duration());
        if let (Some(playing), true) = (player.animation_mut(entry.node), length > 0.0) {
            playing.seek_to((playing.seek_time() + left).rem_euclid(length));
        }
    }
}

/// Makes each element's scene, anew when it shows another model.
fn build_stages(
    mut commands: Commands,
    server: Res<AssetServer>,
    views: Query<(Entity, &ModelView, Option<&StagesOf>, Option<&look::ModelLook>)>,
    stages: Query<&Stage>,
    (mut meshes, mut standards): (ResMut<Assets<Mesh>>, Option<ResMut<Assets<StandardMaterial>>>),
) {
    let mut taken: HashSet<usize> = stages.iter().map(|s| s.layer).collect();
    for (element, view, staged, looked) in &views {
        let now = staged.and_then(|s| s.0.first().copied());
        let made_for = now.and_then(|s| stages.get(s).ok()).map(|s| s.model.as_str());
        // A tool's shape, where it shows no model's file.
        let shape = looked.and_then(|look| look.shape.as_ref()).filter(|_| view.model.is_empty());
        let shape_key = shape.map(look::shape_key);
        // A tool's particle system, where it shows neither.
        let only_particles = view.model.is_empty() && shape.is_none() && looked.is_some_and(|look| look.particles.is_some());
        let wanted = Some(view.model.as_str()).filter(|model| !model.is_empty()).or(shape_key.as_deref()).or(only_particles.then_some(look::PARTICLES_KEY));
        if made_for == wanted {
            continue;
        }
        if let Some(old) = now {
            commands.entity(old).despawn();
        }
        let Some(model) = wanted else { continue };
        let animation = &view.animation;
        let layer = (FIRST_LAYER..).find(|layer| taken.insert(*layer)).unwrap_or(FIRST_LAYER);
        let stage = commands.spawn((Name::new("Model in a Widget"), StageFor(element), Effect, Transform::default(), Visibility::default())).id();
        // As the level loads it, so a file that's in both is read once.
        let file;
        let holder = commands.spawn((Name::new("Model"), Effect, ChildOf(stage), Transform::default(), Visibility::default())).id();
        if only_particles {
            // Nothing but what plays them, put under the root (`look::play_particles`).
            file = UntypedHandle::from(Handle::<Scene>::default());
        } else if let Some(shape) = shape {
            // Plain white, as a shape placed in a level.
            file = UntypedHandle::from(Handle::<Scene>::default());
            if let Some(standards) = standards.as_mut() {
                let mesh = shape.mesh();
                // Its bounds, which Bevy leaves to the file's loader for a stage's parts.
                let bounds = bevy::render::mesh::MeshAabb::compute_aabb(&mesh).unwrap_or_default();
                let part = (Name::new("Shape"), Mesh3d(meshes.add(mesh)), MeshMaterial3d(standards.add(StandardMaterial::default())), bounds);
                commands.spawn((part, ChildOf(holder), Transform::default(), Visibility::default()));
            }
        } else if animation.is_empty() {
            let scene: Handle<Scene> = server.load(GltfAssetLabel::Scene(0).from_asset(model.to_owned()));
            file = scene.clone().untyped();
            commands.entity(holder).insert(SceneRoot(scene));
        } else {
            let gltf: Handle<Gltf> = server.load(model.to_owned());
            file = gltf.clone().untyped();
            commands.entity(holder).insert(AnimatedModel { gltf, autoplay: Some(animation.to_owned()) });
        }
        let camera = commands
            .spawn((
                Name::new("Camera"),
                ChildOf(stage),
                Camera3d::default(),
                Camera {
                    order: STAGE_ORDER,
                    is_active: false,
                    clear_color: ClearColorConfig::Custom(Color::NONE),
                    // None until there's one, not the window.
                    target: RenderTarget::Image(Handle::<Image>::default().into()),
                    ..default()
                },
                Projection::from(PerspectiveProjection::default()),
                Msaa::Off,
                Tonemapping::None,
                // No lights to share out over the picture.
                ClusterConfig::Single,
                IgnorePostProcessVolumes,
                RenderLayers::layer(layer),
            ))
            .id();
        commands.entity(stage).insert(Stage {
            model: model.to_owned(),
            animation: animation.to_owned(),
            looked_for: false,
            layer,
            holder,
            file,
            camera,
            particles: None,
            tried: None,
            posing: default(),
            materials: HashMap::new(),
            files: HashMap::new(),
            ball: None,
            failed: false,
            anew: false,
            drawn: None,
            frames_left: 0,
            waited: 0,
            shown: None,
            next: None,
        });
    }
}

/// Has each model play the clip its element says now, from its start, on what's shown:
/// its picture never goes away for that.
fn change_clips(
    mut commands: Commands,
    server: Res<AssetServer>,
    views: Query<&ModelView>,
    mut stages: Query<(&mut Stage, &StageFor)>,
    mut holders: Query<(&mut AnimatedModel, Option<&AnimationLibrary>)>,
    mut players: Query<&mut AnimationPlayer>,
    mut parts: Query<(&OnStage, &mut Transform)>,
    children: Query<&Children>,
) {
    for (mut stage, of) in &mut stages {
        let Some(view) = views.get(of.0).ok().filter(|view| view.animation != stage.animation) else { continue };
        stage.animation = view.animation.clone();
        (stage.looked_for, stage.drawn) = (false, None);
        let autoplay = Some(view.animation.clone());
        let Ok((mut model, library)) = holders.get_mut(stage.holder) else {
            // Shown without its file's clips so far: its parts come anew with them.
            let gltf: Handle<Gltf> = server.load(stage.model.clone());
            stage.file = gltf.clone().untyped();
            commands.entity(stage.holder).insert(AnimatedModel { gltf, autoplay });
            continue;
        };
        // For when its parts come, or come again.
        model.autoplay = autoplay;
        let Some(library) = library else { continue };
        let Some(mut player) = library.player.and_then(|p| players.get_mut(p).ok()) else { continue };
        player.stop_all();
        for part in children.iter_descendants(stage.holder) {
            if let Ok((rest, mut at)) = parts.get_mut(part) {
                *at = rest.0;
            }
        }
        if let Some(entry) = library.clips.get(&view.animation) {
            player.start(entry.node).repeat();
        }
    }
}

/// Gives what a model's file holds, in the frame it comes out of it, what keeps it
/// on its stage. Lights and cameras from the file are left out.
#[allow(clippy::type_complexity)]
fn dress_stages(
    mut commands: Commands,
    mut stages: Query<(&mut Stage, &StageFor)>,
    views: Query<&ModelView>,
    roots: Query<Ref<SceneRoot>>,
    children: Query<&Children>,
    fresh: Query<(&Transform, Option<&MeshMaterial3d<StandardMaterial>>, Option<&Mesh3d>), Without<OnStage>>,
    standards: Option<Res<Assets<StandardMaterial>>>,
    mut materials: ResMut<Assets<NosMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    for (mut stage, of) in &mut stages {
        let Ok(view) = views.get(of.0) else { continue };
        if roots.get(stage.holder).is_ok_and(|r| r.is_changed()) && !stage.materials.is_empty() {
            // Its file changed in the editor: the parts come anew, and its materials.
            stage.materials.clear();
        }
        let tried = stage.tried.as_ref().map(|(_, holder)| *holder);
        let own = children.iter_descendants(stage.holder).map(|part| (part, true));
        let with_it = tried.into_iter().flat_map(|tried| children.iter_descendants(tried)).map(|part| (part, false));
        for (part, its_own) in own.chain(with_it) {
            let Ok((rest, material, mesh)) = fresh.get(part) else { continue };
            let mut entity = commands.entity(part);
            entity.insert(RenderLayers::layer(stage.layer)).remove::<(Camera, PointLight, SpotLight, DirectionalLight)>();
            let Some(mesh) = mesh else {
                entity.insert(OnStage(*rest));
                continue;
            };
            entity.insert((Effect, NoWireframe, NotShadowCaster, NotShadowReceiver, NoFrustumCulling));
            // (Another one shown with it changes the picture, not the model.)
            if its_own { stage.ball = None } else { stage.drawn = None }
            // Not there yet: looked at again in the next frame.
            let Some(standard) = material else { continue };
            let Some(standard_look) = standards.as_ref().and_then(|s| s.get(&standard.0)) else { continue };
            let own = stage.materials.entry(standard.0.id()).or_insert_with(|| {
                materials.add(NosMaterial { own_light: Some(view.own_light()), vertex_color_is_lighting: false, ..from_standard(standard_look) })
            });
            entity.remove::<MeshMaterial3d<StandardMaterial>>().insert((OnStage(*rest), MeshMaterial3d(own.clone())));
            if standard_look.normal_map_texture.is_some() {
                add_tangents(&mut meshes, &mesh.0);
            }
        }
    }
}

/// A material file a stage shows in its model's slots.
struct StageFile {
    file: Handle<MaterialAsset>,
    /// What it's drawn with once read.
    made: Option<Handle<NosMaterial>>,
    /// The textures it's made again as one is read, fails or changes.
    follows: Vec<Handle<Image>>,
    /// An instance's parents' files: it's made again as one changes.
    parents: Vec<AssetId<MaterialAsset>>,
}

/// A part of a stage's model showing a material file in place of its own: its own.
#[derive(Component)]
struct StageOwn(Handle<NosMaterial>);

/// Shows the material files a tool asks for in the slots of its model
/// ([`look::ModelLook::materials`]), each lit by the model's own light, and its own again
/// where it asks for none; made again as a file changes, so its preview follows.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn dress_slots(
    mut commands: Commands,
    mut stages: Query<(&mut Stage, &StageFor)>,
    (views, looks): (Query<&ModelView>, Query<&look::ModelLook>),
    children: Query<&Children>,
    parts: Query<(&MeshMaterial3d<NosMaterial>, Option<&StageOwn>, Option<&GltfMaterialName>), With<OnStage>>,
    (files_read, mut files): (Option<Res<Assets<MaterialAsset>>>, Option<ResMut<MaterialFiles>>),
    (mut events, mut image_events, mut image_failures): (EventReader<AssetEvent<MaterialAsset>>, EventReader<AssetEvent<Image>>, EventReader<AssetLoadFailedEvent<Image>>),
    server: Res<AssetServer>,
    (mut materials, mut images): (ResMut<Assets<NosMaterial>>, ResMut<Assets<Image>>),
) {
    let changed: HashSet<AssetId<MaterialAsset>> = events
        .read()
        .filter_map(|event| match event {
            AssetEvent::Added { id } | AssetEvent::Modified { id } | AssetEvent::LoadedWithDependencies { id } => Some(*id),
            _ => None,
        })
        .collect();
    // Only their own textures: a video's frames are no one's here.
    let images_changed = crate::material::images_changed(&mut image_events, &mut image_failures);
    let (Some(files_read), Some(files)) = (files_read, files.as_mut()) else { return };
    let none = BTreeMap::new();
    for (mut stage, of) in &mut stages {
        let stage = &mut *stage;
        let wanted = looks.get(of.0).map_or(&none, |look| &look.materials);
        if wanted.is_empty() && stage.files.is_empty() {
            continue;
        }
        let Ok(view) = views.get(of.0) else { continue };
        stage.files.retain(|path, _| wanted.values().any(|one| one == path));
        for path in wanted.values() {
            stage.files.entry(path.clone()).or_insert_with(|| StageFile { file: server.load(path.clone()), made: None, follows: Vec::new(), parents: Vec::new() });
        }
        for (path, one) in stage.files.iter_mut() {
            let Some(read) = files_read.get(one.file.id()) else { continue };
            let texture_changed = one.follows.iter().any(|texture| {
                images_changed.contains(&texture.id()) || crate::material::shows_unreadable(one.made.as_ref().and_then(|m| materials.get(m)), texture, &images, &server)
            });
            let parent_changed = one.parents.iter().any(|parent| changed.contains(parent));
            if one.made.is_some() && !changed.contains(&one.file.id()) && !texture_changed && !parent_changed {
                continue;
            }
            // (An instance whose parent is still being read: as it was until then.)
            let Some((surface, follows, parents)) = files.surface_of(read, path, &files_read, &server, &mut images) else { continue };
            one.parents = parents;
            let surface = NosMaterial { own_light: Some(view.own_light()), vertex_color_is_lighting: false, ..surface };
            match &one.made {
                Some(made) => drop(materials.insert(made.id(), surface)),
                None => one.made = Some(materials.add(surface)),
            }
            one.follows = follows;
            stage.drawn = None;
        }
        for part in children.iter_descendants(stage.holder) {
            let Ok((shown, own, name)) = parts.get(part) else { continue };
            let own_material = own.map_or(&shown.0, |own| &own.0);
            let file = wanted.get(crate::material::slot_name(name)).and_then(|path| stage.files.get(path)?.made.clone());
            let target = file.unwrap_or_else(|| own_material.clone());
            if target == shown.0 {
                continue;
            }
            let mut entity = commands.entity(part);
            if target == *own_material {
                entity.remove::<StageOwn>();
            } else if own.is_none() {
                entity.insert(StageOwn(shown.0.clone()));
            }
            entity.insert(MeshMaterial3d(target));
            stage.drawn = None;
        }
    }
}

/// What can be there of a stage's model.
enum Parts {
    Waiting,
    /// In this ball.
    Ready(Vec3, f32),
    /// Nothing in it is drawn.
    Empty,
}

type PartOf<'a> =
    (&'a Transform, Option<&'a OnStage>, Has<Mesh3d>, Option<&'a Aabb>, Option<&'a MeshMaterial3d<NosMaterial>>, Option<&'a SkinnedMesh>);

/// Whether all of the model under `holder` is there, and the ball it fits in, from
/// where its parts are in it at rest (not where they were last drawn: they're new).
fn parts_of(
    holder: Entity,
    children: &Query<&Children>,
    parts: &Query<PartOf, Without<Stage>>,
    materials: &Assets<NosMaterial>,
    skins: Option<&Assets<SkinnedMeshInverseBindposes>>,
    server: &AssetServer,
) -> Parts {
    let Ok(roots) = children.get(holder) else { return Parts::Waiting };
    let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    let mut add = |at: Affine3A, aabb: &Aabb| {
        for corner in 0..8 {
            let side = |bit: i32| if corner & bit == 0 { -1.0 } else { 1.0 };
            let point = at.transform_point3a(aabb.center + aabb.half_extents * Vec3A::new(side(1), side(2), side(4)));
            (low, high) = (low.min(point.into()), high.max(point.into()));
        }
    };
    let mut places: HashMap<Entity, Affine3A> = HashMap::new();
    let mut skinned: Vec<(&SkinnedMesh, &Aabb)> = Vec::new();
    let mut stack: Vec<(Entity, Affine3A)> = roots.iter().map(|e| (e, Affine3A::IDENTITY)).collect();
    while let Some((part, holds)) = stack.pop() {
        let Ok((at, rest, has_mesh, aabb, material, skin)) = parts.get(part) else { continue };
        let at = holds * rest.map_or(at, |rest| &rest.0).compute_affine();
        stack.extend(children.get(part).into_iter().flatten().map(|e| (*e, at)));
        places.insert(part, at);
        if !has_mesh {
            continue;
        }
        let (Some(aabb), Some(material)) = (aabb, material.and_then(|m| materials.get(&m.0))) else { return Parts::Waiting };
        if textures(material).any(|t| matches!(server.get_load_state(t), Some(LoadState::NotLoaded | LoadState::Loading))) {
            return Parts::Waiting;
        }
        match skin {
            Some(skin) => skinned.push((skin, aabb)),
            None => add(at, aabb),
        }
    }
    // One with bones is where they put it, not where its object is: each of its corners
    // between where its bones would.
    for (skin, aabb) in skinned {
        let Some(back) = skins.and_then(|skins| skins.get(&skin.inverse_bindposes)) else { return Parts::Waiting };
        for (joint, back) in skin.joints.iter().zip(back.iter()) {
            if let Some(place) = places.get(joint) {
                add(*place * Affine3A::from_mat4(*back), aabb);
            }
        }
    }
    if !low.is_finite() || !high.is_finite() {
        return Parts::Empty;
    }
    // A little room, also for something flat or of no size.
    Parts::Ready((low + high) / 2.0, ((high - low).length() / 2.0 * 1.04).max(1e-4))
}

fn textures(material: &NosMaterial) -> impl Iterator<Item = AssetId<Image>> + '_ {
    [&material.texture, &material.normal_map, &material.metallic_roughness_map].into_iter().flatten().map(Handle::id)
}

/// Puts a tool's screen effects ([`look::ModelLook::effects`]) on its stage's camera.
fn look_effects(mut commands: Commands, stages: Query<(&Stage, &StageFor)>, looks: Query<&look::ModelLook>, effects: Query<Option<&crate::render::screen_effect::ScreenEffects>>) {
    use crate::render::screen_effect::{ScreenEffect, ScreenEffects};
    for (stage, of) in &stages {
        let Ok(look) = looks.get(of.0) else { continue };
        let wanted = ScreenEffects(look.effects.iter().map(|shader| ScreenEffect { shader: shader.clone(), ..default() }).collect());
        let now = effects.get(stage.camera).ok().flatten();
        if now.map_or(!wanted.0.is_empty(), |now| *now != wanted) {
            commands.entity(stage.camera).insert(wanted);
        }
    }
}

/// Turns, frames and lights each model as its element says, draws it if that
/// changed anything seen, and puts finished pictures on the nodes.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn draw_stages(
    mut commands: Commands,
    mut stages: Query<(&mut Stage, &StageFor)>,
    views: Query<&ModelView>,
    nodes: Query<(Entity, &WidgetPart, &ModelNode, &ComputedNode, &GlobalTransform, Option<&CalculatedClip>, Option<&MaterialNode<ModelPicture>>)>,
    visibility: Query<(&Visibility, Option<&ChildOf>)>,
    mut cameras: Query<(&mut Camera, Has<NosScreenCamera>)>,
    mut projections: Query<&mut Projection>,
    mut moved: ParamSet<(Query<&mut Transform>, Query<PartOf, Without<Stage>>)>,
    children: Query<&Children>,
    (libraries, mut looks): (Query<&AnimationLibrary>, Query<(&look::ModelLook, &mut look::LookedAt)>),
    (server, skins): (Res<AssetServer>, Option<Res<Assets<SkinnedMeshInverseBindposes>>>),
    target: Option<Res<NosRenderTarget>>,
    (waiting, mut failures): (Res<PipelinesWaiting>, EventReader<UntypedAssetLoadFailedEvent>),
    (mut changed_materials, mut changed_images): (EventReader<AssetEvent<NosMaterial>>, EventReader<AssetEvent<Image>>),
    (mut materials, mut images, mut pictures): (ResMut<Assets<NosMaterial>>, ResMut<Assets<Image>>, Option<ResMut<Assets<ModelPicture>>>),
) {
    let failed: Vec<String> = failures.read().map(|f| f.path.without_label().to_string()).collect();
    let changed_materials: HashSet<AssetId<NosMaterial>> =
        changed_materials.read().filter_map(|e| if let AssetEvent::Modified { id } = e { Some(*id) } else { None }).collect();
    let changed_images: HashSet<AssetId<Image>> = changed_images
        .read()
        .filter_map(|e| if let AssetEvent::Added { id } | AssetEvent::Modified { id } = e { Some(*id) } else { None })
        .collect();

    // As it is this moment: Bevy works it out after this, and a widget that's changed
    // every frame is all new nodes.
    let is_shown = |mut node: Entity| loop {
        match visibility.get(node) {
            Ok((Visibility::Hidden, _)) => return false,
            Ok((Visibility::Inherited, Some(parent))) => node = parent.parent(),
            _ => return true,
        }
    };

    for (mut stage, of) in &mut stages {
        let stage = &mut *stage;
        let Ok(view) = views.get(of.0) else { continue };
        let mut looked = looks.get_mut(of.0).ok();

        // Its model: there, still coming, or not until its file is put right.
        if stage.ball.is_none() {
            let unreadable = failed.contains(&stage.model) || matches!(server.get_load_state(&stage.file), Some(LoadState::Failed(_)));
            let why = match parts_of(stage.holder, &children, &moved.p1(), &materials, skins.as_deref(), &server) {
                Parts::Ready(middle, radius) => {
                    (stage.ball, stage.drawn) = (Some((middle, radius)), None);
                    (stage.failed, stage.anew) = (false, true);
                    None
                }
                // A tool shows also one with only bones.
                Parts::Empty if looked.is_some() => {
                    (stage.ball, stage.drawn, stage.anew) = (Some((Vec3::ZERO, 1.0)), None, true);
                    None
                }
                _ if unreadable => Some("can't be read, so nothing is shown"),
                Parts::Empty => Some("has nothing in it to show"),
                Parts::Waiting => None,
            };
            if let Some(why) = why.filter(|_| !stage.failed) {
                // (A tool says so itself.)
                if looked.is_none() {
                    warn!("widgets.set_model: \"{}\" {why}", stage.model);
                }
                stage.failed = true;
            }
        }
        let library = libraries.get(stage.holder).ok();
        let plays = library.is_some_and(|l| l.clips.contains_key(&stage.animation));
        if let Some(library) = library.filter(|_| !stage.looked_for) {
            stage.looked_for = true;
            if !plays && !stage.animation.is_empty() {
                let there = library.clip_names().join(", ");
                warn!("widgets.set_model_animation: \"{}\" has no clip \"{}\" (it has: {there})", stage.model, stage.animation);
            }
        }

        // The node that shows it, and how large.
        let node = nodes.iter().find(|(_, part, ..)| part.element == Some(of.0));
        let of_look = looked.as_ref().map(|(look, _)| look.size).filter(|size| size.min_element() > 0);
        let seen = of_look.or_else(|| node.and_then(|(entity, _, node, laid_out, at, clip, _)| {
            let (on, is_screen) = cameras.get(node.camera).map(|(c, screen)| (c.is_active, screen)).ok()?;
            let area = Rect::from_center_size(at.translation().truncate(), laid_out.size());
            let in_view = clip.is_none_or(|clip| !clip.clip.intersect(area).is_empty());
            // A part of the picture's pixels: as the 3D picture's, on the screen.
            let scale = target.as_ref().filter(|_| is_screen).map_or(1.0, |t| t.scale);
            let size = (laid_out.size() * scale).round().clamp(Vec2::ZERO, Vec2::splat(MOST_PIXELS)).as_uvec2();
            (on && in_view && is_shown(entity) && node.opacity > 0.0 && size.min_element() > 0).then_some(size)
        }));

        let compiling = waiting.0.load(Ordering::Relaxed);
        stage.waited = if compiling { stage.waited.saturating_add(1) } else { 0 };
        let compiling = compiling && stage.waited < MOST_WAITED;

        // A picture that's complete takes the old one's place.
        if let Some(next) = &mut stage.next {
            if compiling {
                next.frames = 0;
            } else if next.frames > next.wait {
                stage.shown = stage.next.take();
            }
        }

        let mut draws = false;
        if let (Some((middle, radius)), Some(size)) = (stage.ball, seen) {
            // One being drawn for another size is finished first, however fast that
            // changes: there's always something new to show.
            let fits = |p: &Option<StagePicture>| p.as_ref().is_some_and(|p| p.size == size);
            if stage.anew || (stage.next.is_none() && !fits(&stage.shown)) {
                let mut image = camera_picture(size);
                image.data = None;
                let image = images.add(image);
                let material = pictures.as_mut().map(|p| p.add(ModelPicture { opacity: Vec4::ONE, picture: image.clone() }));
                // What only changed its size has all it needs on the graphics card.
                let wait = if stage.anew { FRAMES } else { 1 };
                stage.next = Some(StagePicture { image, material: material.unwrap_or_default(), size, frames: 0, wait });
                stage.anew = false;
            } else if fits(&stage.shown) && stage.next.as_ref().is_some_and(|next| next.wait < FRAMES) {
                stage.next = None;
            }
            let size = stage.next.as_ref().or(stage.shown.as_ref()).map_or(size, |p| p.size);
            let now = (view.clone(), looked.as_ref().map(|(look, _)| (*look).clone()), size);
            let touched = stage.materials.values().chain(stage.files.values().filter_map(|one| one.made.as_ref())).any(|m| {
                changed_materials.contains(&m.id()) || (!changed_images.is_empty() && materials.get(m).is_some_and(|m| textures(m).any(|t| changed_images.contains(&t))))
            });
            if stage.drawn.as_ref() != Some(&now) {
                let turn = view.model_turn();
                let (at, lens, model_at) = match &looked {
                    Some((look, _)) => (look.camera(), look.lens(), Transform::IDENTITY),
                    None => {
                        let (at, lens) = view.camera(radius, size.x as f32 / size.y as f32);
                        (at, lens, Transform::from_translation(turn * -middle).with_rotation(turn))
                    }
                };
                let mut transforms = moved.p0();
                if let Ok(mut model) = transforms.get_mut(stage.holder) {
                    *model = model_at;
                }
                if let Ok(mut camera) = transforms.get_mut(stage.camera) {
                    *camera = at;
                }
                if let Ok(mut projection) = projections.get_mut(stage.camera) {
                    *projection = Projection::from(lens);
                }
                let method = looked.as_ref().and_then(|(look, _)| look.lighting);
                let light = Some(OwnLight { method, ..view.own_light() });
                for material in stage.materials.values().chain(stage.files.values().filter_map(|one| one.made.as_ref())) {
                    if materials.get(material).is_some_and(|m| m.own_light != light) {
                        if let Some(material) = materials.get_mut(material) {
                            material.own_light = light;
                        }
                    }
                }
                stage.drawn = Some(now);
                stage.frames_left = FRAMES;
            }
            if touched || compiling {
                stage.frames_left = FRAMES;
            }
            draws = stage.frames_left > 0 || stage.next.is_some() || plays;
            stage.frames_left = stage.frames_left.saturating_sub(1);
        }
        if let Ok((mut camera, _)) = cameras.get_mut(stage.camera) {
            if draws {
                if let Some(picture) = stage.next.as_mut().or(stage.shown.as_mut()) {
                    picture.frames = picture.frames.saturating_add(1);
                    if !matches!(&camera.target, RenderTarget::Image(image) if image.handle == picture.image) {
                        camera.target = RenderTarget::Image(picture.image.clone().into());
                    }
                }
                if let Some((look, _)) = &looked {
                    camera.clear_color = ClearColorConfig::Custom(look.background);
                }
            }
            if camera.is_active != draws {
                camera.is_active = draws;
            }
        }

        if let Some((_, at)) = &mut looked {
            let (picture, failed) = (stage.shown.as_ref().map(|shown| shown.image.clone()), stage.failed);
            if at.picture != picture || at.failed != failed {
                (at.picture, at.failed) = (picture, failed);
            }
        }

        // The node shows the last one that was complete.
        let Some((entity, _, node, .., has)) = node else { continue };
        let Some(shown) = &stage.shown else {
            if has.is_some() {
                commands.entity(entity).remove::<MaterialNode<ModelPicture>>();
            }
            continue;
        };
        if has.is_none_or(|has| has.0 != shown.material) {
            commands.entity(entity).insert(MaterialNode(shown.material.clone()));
        }
        if let Some(pictures) = &mut pictures {
            let opacity = Vec4::splat(node.opacity);
            if pictures.get(&shown.material).is_some_and(|p| p.opacity != opacity) {
                if let Some(picture) = pictures.get_mut(&shown.material) {
                    picture.opacity = opacity;
                }
            }
        }
    }

    // One whose model was taken away.
    for (entity, part, .., has) in &nodes {
        let shows = part.element.and_then(|e| views.get(e).ok()).is_some_and(|v| !v.model.is_empty());
        if has.is_some() && !shows {
            commands.entity(entity).remove::<MaterialNode<ModelPicture>>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::render::camera::CameraProjection;
    use crate::{
        pause::{set_held, set_paused},
        testing::test_app_with,
        widget::{element, WidgetControl, WidgetEvent, WidgetPlugin, WidgetPointer, WidgetType},
    };

    /// A model element on the player's screen, drawn at 1920 by 1080, whose node is
    /// put in the middle, 400 by 200 pixels (no layout is worked out here).
    fn shown() -> (App, Entity, Entity) {
        let mut app = test_app_with(60.0, WidgetPlugin);
        let image = app.world_mut().resource_mut::<Assets<Image>>().add(camera_picture(UVec2::new(1920, 1080)));
        let camera = app.world_mut().spawn((NosScreenCamera, Camera { target: RenderTarget::Image(image.into()), ..default() })).id();
        let root = element::create_on_screen(app.world_mut(), 0);
        let model = element::add(app.world_mut(), root, WidgetType::Model, "Model").unwrap();
        app.update();
        app.world_mut().resource_mut::<WidgetPointer>().camera = Some(camera);
        (app, root, model)
    }

    fn node(app: &mut App) -> Entity {
        let node = app.world_mut().query_filtered::<Entity, With<ModelNode>>().single(app.world()).unwrap();
        let at = ComputedNode { size: Vec2::new(400.0, 200.0), ..ComputedNode::DEFAULT };
        app.world_mut().entity_mut(node).insert((at, GlobalTransform::from_xyz(960.0, 540.0, 0.0), InheritedVisibility::VISIBLE));
        node
    }

    fn view(app: &App, model: Entity) -> ModelView {
        app.world().get::<ModelView>(model).unwrap().clone()
    }

    fn point(app: &mut App, at: [f32; 2], change: impl FnOnce(&mut WidgetPointer)) {
        let mut pointer = app.world_mut().resource_mut::<WidgetPointer>();
        pointer.position = Some(at.into());
        change(&mut pointer);
        app.update();
    }

    #[test]
    fn its_numbers_are_kept_in_their_limits_and_nonsense_is_left_out() {
        let (mut app, root, model) = shown();
        let world = app.world_mut();
        let turn = |world: &mut World, turn: Vec3| {
            change(world, model, "set_model_turn", &turn.to_array(), |v| v.turn = turn);
            world.get::<ModelView>(model).unwrap().turn
        };
        assert_eq!(turn(world, Vec3::new(370.0, 100.0, -190.0)), Vec3::new(10.0, 90.0, 170.0));
        assert_eq!(turn(world, Vec3::new(f32::NAN, 0.0, 0.0)), Vec3::new(10.0, 90.0, 170.0), "left as it was");
        // The wrong way round; what's there is put within them at once.
        change(world, model, "set_model_limits", &[], |v| (v.pitch_limits, v.zoom_limits) = ([30.0, -20.0], [2.0, 0.0]));
        let view = world.get::<ModelView>(model).unwrap().clone();
        assert_eq!((view.pitch_limits, view.zoom_limits, view.turn.y), ([-20.0, 30.0], [0.05, 2.0], 30.0));
        change(world, model, "set_model_zoom", &[], |v| v.zoom = 9.0);
        assert_eq!(world.get::<ModelView>(model).unwrap().zoom, 2.0);
        // The root shows none.
        change(world, root, "set_model", &[], |_| panic!("not a model"));
    }

    #[test]
    fn the_mouse_turns_and_zooms_it_only_when_told_to_also_in_a_pause() {
        let (mut app, _, model) = shown();
        let first = node(&mut app);
        assert!(app.world().get::<WidgetControl>(first).is_none(), "the mouse is left to what's behind it");
        element::set_model_mouse(app.world_mut(), model, 1.0, 1.0);
        app.update();
        node(&mut app);
        set_paused(app.world_mut(), true);
        app.update();

        // Pressed beside it, then on it: 50 pixels are a quarter of its shorter side.
        point(&mut app, [100.0, 540.0], |p| (p.pressed, p.held) = (true, true));
        point(&mut app, [960.0, 540.0], |_| {});
        assert_eq!(view(&app, model).turn, Vec3::ZERO);
        point(&mut app, [960.0, 540.0], |p| (p.released, p.held) = (true, false));
        point(&mut app, [960.0, 540.0], |p| (p.pressed, p.held) = (true, true));
        assert_eq!(view(&app, model).turn, Vec3::ZERO, "not yet moved");
        point(&mut app, [1010.0, 520.0], |_| {});
        assert!((view(&app, model).turn - Vec3::new(45.0, -18.0, 0.0)).length() < 1e-3, "{}", view(&app, model).turn);
        // Past its edge it's still held.
        point(&mut app, [1210.0, 520.0], |_| {});
        assert!((view(&app, model).turn.x + 135.0).abs() < 1e-3, "45 and 180 more: {}", view(&app, model).turn);
        // Held by the editor nothing is done to it.
        set_held(app.world_mut(), true);
        app.update();
        point(&mut app, [1300.0, 520.0], |p| p.scroll = 1.0);
        assert_eq!(view(&app, model).zoom, 1.0);
        set_held(app.world_mut(), false);
        app.update();
        point(&mut app, [1210.0, 520.0], |p| (p.released, p.held, p.scroll) = (true, false, 0.0));
        let turned = view(&app, model).turn;
        point(&mut app, [960.0, 540.0], |_| {});
        assert_eq!(view(&app, model).turn, turned, "let go of");

        point(&mut app, [960.0, 540.0], |p| p.scroll = 2.0);
        assert!((view(&app, model).zoom - 1.21).abs() < 1e-4);
        point(&mut app, [960.0, 540.0], |p| p.scroll = -60.0);
        assert_eq!(view(&app, model).zoom, 0.5);
        point(&mut app, [100.0, 540.0], |p| p.scroll = 2.0);
        assert_eq!(view(&app, model).zoom, 0.5, "not over it");
        assert!(app.world().resource::<Events<WidgetEvent>>().is_empty(), "it isn't a button");
    }

    /// The wheel is for what's on top: a list over a model scrolls, a model in a list or
    /// over one zooms.
    #[test]
    fn the_wheel_is_taken_by_a_model_only_when_it_is_over_the_scroll_box() {
        let (mut app, root, model) = shown();
        element::set_model_mouse(app.world_mut(), model, 1.0, 1.0);
        element::add(app.world_mut(), root, WidgetType::ScrollBox, "List").unwrap();
        // In a menu's pause: physics, while it runs, puts the nodes back where no layout is.
        set_paused(app.world_mut(), true);
        app.update();
        let drawn = node(&mut app);
        let list = app.world_mut().query_filtered::<Entity, With<crate::widget::input::ScrollArea>>().single(app.world()).unwrap();
        for (list_at, scrolled, zoomed) in [(20, 40.0, 1.0), (5, 40.0, 1.0 / 1.21)] {
            let at = |stack_index| ComputedNode { size: Vec2::new(400.0, 200.0), stack_index, ..ComputedNode::DEFAULT };
            app.world_mut().entity_mut(list).insert((at(list_at), GlobalTransform::from_xyz(960.0, 540.0, 0.0), InheritedVisibility::VISIBLE));
            app.world_mut().entity_mut(drawn).insert(at(10));
            point(&mut app, [960.0, 540.0], |p| p.scroll = -2.0);
            let offset = app.world().get::<ScrollPosition>(list).unwrap().offset_y * 480.0 / 1080.0;
            let zoom = view(&app, model).zoom;
            assert!((offset - scrolled).abs() < 1e-3 && (zoom - zoomed).abs() < 1e-4, "list at {list_at}: {offset} {zoom}");
        }
    }

    /// Words changed beside it make its widget's nodes anew: the hand keeps it.
    #[test]
    fn it_is_dragged_on_while_its_widget_is_drawn_again() {
        let (mut app, root, model) = shown();
        element::set_model_mouse(app.world_mut(), model, 1.0, 0.0);
        set_paused(app.world_mut(), true);
        app.update();
        let first = node(&mut app);
        point(&mut app, [960.0, 540.0], |p| (p.pressed, p.held) = (true, true));
        point(&mut app, [980.0, 540.0], |_| {});
        element::add(app.world_mut(), root, WidgetType::Text, "Hint").unwrap();
        point(&mut app, [1000.0, 540.0], |_| {});
        assert_ne!(node(&mut app), first, "drawn again");
        point(&mut app, [1060.0, 540.0], |_| {});
        assert!((view(&app, model).turn.x - 90.0).abs() < 1e-3, "100 pixels, all of them: {}", view(&app, model).turn);
        point(&mut app, [1060.0, 540.0], |p| (p.released, p.held) = (true, false));
        let turned = view(&app, model).turn;
        element::add(app.world_mut(), root, WidgetType::Text, "More").unwrap();
        point(&mut app, [1000.0, 540.0], |_| {});
        node(&mut app);
        point(&mut app, [900.0, 540.0], |_| {});
        assert_eq!(view(&app, model).turn, turned, "let go of");
    }

    #[test]
    fn it_spins_also_in_the_games_pause() {
        let (mut app, _, model) = shown();
        change(app.world_mut(), model, "set_model_spin", &[], |v| v.spin = 60.0);
        for _ in 0..30 {
            app.update();
        }
        let turned = view(&app, model).turn.x;
        assert!((turned - 30.0).abs() < 2.5, "{turned}");
        set_paused(app.world_mut(), true);
        for _ in 0..30 {
            app.update();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let paused = view(&app, model).turn.x;
        assert!(paused > turned + 1.0, "{paused}");
        set_held(app.world_mut(), true);
        (0..3).for_each(|_| app.update());
        let held = view(&app, model).turn.x;
        (0..10).for_each(|_| app.update());
        assert_eq!(view(&app, model).turn.x, held, "not while the editor holds the game");
    }

    /// All of the ball is seen however it's turned, whatever the shape of the
    /// picture and the lens, and the camera never goes into it.
    #[test]
    fn a_model_fits_whatever_the_picture_and_the_lens() {
        for (aspect, lens, above) in [(1.0, 28.0, 22.0), (3.0, 60.0, -80.0), (0.25, 5.0, 0.0), (0.5, 120.0, 90.0)] {
            let view = ModelView { lens, seen_from: [30.0, above], ..default() };
            let (at, seen) = view.camera(2.0, aspect);
            let matrix = Projection::from(seen.clone()).get_clip_from_view() * at.compute_matrix().inverse();
            let mut widest = 0.0f32;
            for (x, y) in (0..40).flat_map(|x| (0..20).map(move |y| (x as f32 * 0.157, y as f32 * 0.157))) {
                let point = Vec3::new(x.sin() * y.sin(), y.cos(), x.cos() * y.sin()) * 2.0;
                let on = matrix.project_point3(point);
                widest = widest.max(on.x.abs()).max(on.y.abs());
                let away = -(at.compute_matrix().inverse().transform_point3(point)).z;
                assert!(away > seen.near && away < seen.far);
                // A clip may take it far out of the ball: cut off only at the eye.
                let further = -(at.compute_matrix().inverse().transform_point3(point * 4.0)).z;
                assert!(further < seen.far && (further < 0.1 || further > seen.near), "{further} in {} to {}", seen.near, seen.far);
            }
            assert!((0.97..=1.001).contains(&widest), "{aspect} {lens}: {widest}");
            let close = ModelView { zoom: 2.0, ..view };
            assert_eq!(close.camera(2.0, aspect).0, at, "zooming leaves it where it is");
        }
    }

    /// Right, towards the viewer and over, as they see it from anywhere.
    #[test]
    fn it_turns_as_the_viewer_sees_it() {
        for around in [0.0, 30.0, 135.0] {
            let seen = |turn: Vec3, point: Vec3| {
                let view = ModelView { seen_from: [around, 0.0], turn, ..default() };
                let in_front = view.camera_turn();
                in_front.inverse() * (view.model_turn() * (in_front * point))
            };
            let close = |a: Vec3, b: Vec3| assert!((a - b).length() < 1e-5, "{around}: {a} {b}");
            close(seen(Vec3::new(90.0, 0.0, 0.0), Vec3::Z), Vec3::X);
            close(seen(Vec3::new(0.0, 90.0, 0.0), Vec3::Y), Vec3::Z);
            close(seen(Vec3::new(0.0, 90.0, 0.0), Vec3::Z), Vec3::NEG_Y);
            close(seen(Vec3::new(180.0, 90.0, 0.0), Vec3::Y), Vec3::Z);
        }
    }
}
