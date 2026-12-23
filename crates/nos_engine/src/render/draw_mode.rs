//! How the picture is drawn, to look at one part of a level at a time: only its
//! light, its wireframe, what's solid (Unreal's view modes, `EViewModeIndex`;
//! Godot's `Viewport.debug_draw`). And what's drawn at all (Unreal's show flags).
//!
//! Both are resources: the editor's viewport toolbar sets them, and game code
//! with [`ScreenGroup::set_draw_mode`](crate::actor::group::ScreenGroup::set_draw_mode)
//! and [`ScreenGroup::set_show_flag`](crate::actor::group::ScreenGroup::set_show_flag).
//! What game code changes is put back when Play stops.

use bevy::{
    pbr::wireframe::{NoWireframe, WireframeConfig},
    platform::collections::HashMap,
    prelude::*,
    render::mesh::{skinning::SkinnedMesh, MeshTag},
    transform::TransformSystem,
};
use serde::{Deserialize, Serialize};

use crate::{
    character::Character,
    import::ModelCollision,
    level::{LevelObject, NoCollision},
    physics::{object_of, simple_triangles, CollisionPart, NotSolid, PhysicsProp, SolidMeshes},
    shadows::Effect,
    EngineMode,
};

use super::NosMaterial;

/// How surfaces are drawn (Unreal: view mode).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect)]
pub enum DrawMode {
    /// As in the game.
    #[default]
    Lit,
    /// Textures and colours only, no light or fog.
    Unlit,
    /// Only the edges of the triangles, on black.
    Wireframe,
    /// As in the game, with the edges on top.
    LitWireframe,
    /// Light only, on white surfaces: baked, dynamic and the spot light.
    LightingOnly,
    /// How many dynamic lights reach each surface: black none, then blue, green,
    /// yellow, red, white for 5 or more. Each one costs on every vertex.
    LightComplexity,
    /// Only what's solid while playing, as it's solid: blue stays put, orange is a
    /// physics prop. What's solid as a simple shape (a model's hull, box, ball or
    /// capsule, or its parts made to be collision) is drawn as that shape, the rest as
    /// its triangles. Things the player walks through aren't drawn. Unreal's Player
    /// Collision view mode.
    Collision,
    /// The colours stored in the meshes' vertices, as they are.
    VertexColors,
    /// The baked light alone: no dynamic lights, no spot light, no textures.
    BakedLighting,
    /// Lit per pixel, how many texels a metre each object's lightmap has against
    /// the project's (Project Settings > Rendering > Lightmap Resolution): blue
    /// fewer, green about as many, red more, its texels as a check pattern; grey
    /// what has no lightmap (moving things, or none baked yet). Unreal's Lightmap
    /// Density view mode.
    LightmapTexels,
}

impl DrawMode {
    pub const ALL: [DrawMode; 10] = [
        DrawMode::Lit,
        DrawMode::Unlit,
        DrawMode::Wireframe,
        DrawMode::LitWireframe,
        DrawMode::LightingOnly,
        DrawMode::LightComplexity,
        DrawMode::Collision,
        DrawMode::VertexColors,
        DrawMode::BakedLighting,
        DrawMode::LightmapTexels,
    ];

    /// The name the editor shows (Unreal's view modes, in our own words where
    /// they're Unreal's own: Light Count for its Light Complexity).
    pub fn name(self) -> &'static str {
        match self {
            DrawMode::Lit => "Lit",
            DrawMode::Unlit => "Unlit",
            DrawMode::Wireframe => "Wireframe",
            DrawMode::LitWireframe => "Lit Wireframe",
            DrawMode::LightingOnly => "Lighting Only",
            DrawMode::LightComplexity => "Light Count",
            DrawMode::Collision => "Collision",
            DrawMode::VertexColors => "Vertex Colors",
            DrawMode::BakedLighting => "Baked Lighting",
            DrawMode::LightmapTexels => "Lightmap Texels",
        }
    }

    /// From its name, case and spaces ignored: "lighting only", "LitWireframe"
    /// (and "light complexity", Light Count's name before).
    pub fn from_name(name: &str) -> Option<Self> {
        let plain = |s: &str| s.chars().filter(|c| !c.is_whitespace() && *c != '_').collect::<String>().to_lowercase();
        if plain(name) == "lightcomplexity" {
            return Some(DrawMode::LightComplexity);
        }
        Self::ALL.into_iter().find(|mode| plain(mode.name()) == plain(name))
    }

    /// Its number: its place in [`DrawMode::ALL`], also the shader's and C++'s.
    pub fn index(self) -> u32 {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(0) as u32
    }

    pub fn from_index(index: u32) -> Option<Self> {
        Self::ALL.get(index as usize).copied()
    }

    /// Edges drawn over the picture.
    pub fn wireframe(self) -> bool {
        matches!(self, DrawMode::Wireframe | DrawMode::LitWireframe)
    }

    /// Fog is drawn.
    pub fn shows_fog(self) -> bool {
        matches!(self, DrawMode::Lit | DrawMode::LitWireframe)
    }

    /// Light brighter than the screen can show goes through bloom and tone
    /// mapping (lit per pixel, [`super::picture`]). The others show colours to
    /// read, as they are.
    pub fn shows_bright_light(self) -> bool {
        matches!(self, DrawMode::Lit | DrawMode::LitWireframe | DrawMode::LightingOnly)
    }

    /// The sky is drawn, and the fog's colour behind everything.
    pub fn shows_air(self) -> bool {
        matches!(self, DrawMode::Lit | DrawMode::LitWireframe | DrawMode::Unlit)
    }
}

/// What the engine draws (Unreal: show flags). All on by default.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShowFlags {
    pub fog: bool,
    pub sky: bool,
    pub particles: bool,
    /// Things sway in the wind; off, they're at rest.
    pub wind: bool,
}

impl Default for ShowFlags {
    fn default() -> Self {
        Self { fog: true, sky: true, particles: true, wind: true }
    }
}

/// One of the [`ShowFlags`], for `set_show_flag`. The number is C++'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShowFlag {
    Fog = 0,
    Sky = 1,
    Particles = 2,
    Wind = 3,
}

impl ShowFlag {
    pub fn from_index(index: u32) -> Option<Self> {
        [ShowFlag::Fog, ShowFlag::Sky, ShowFlag::Particles, ShowFlag::Wind].get(index as usize).copied()
    }
}

impl ShowFlags {
    pub fn get(&self, flag: ShowFlag) -> bool {
        match flag {
            ShowFlag::Fog => self.fog,
            ShowFlag::Sky => self.sky,
            ShowFlag::Particles => self.particles,
            ShowFlag::Wind => self.wind,
        }
    }

    pub fn set(&mut self, flag: ShowFlag, on: bool) {
        match flag {
            ShowFlag::Fog => self.fog = on,
            ShowFlag::Sky => self.sky = on,
            ShowFlag::Particles => self.particles = on,
            ShowFlag::Wind => self.wind = on,
        }
    }
}

/// [`DrawMode::Collision`]'s colours, given to each mesh in its `MeshTag`.
pub(crate) const COLLISION_STAYS: u32 = 1;
pub(crate) const COLLISION_MOVES: u32 = 2;

/// The mesh's tag was set for [`DrawMode::Collision`]; taken off after.
#[derive(Component)]
pub(crate) struct CollisionTag;

/// What was drawn before Play, put back on Stop.
#[derive(Resource)]
struct BeforePlay(DrawMode, ShowFlags);

pub struct DrawModePlugin;

impl Plugin for DrawModePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DrawMode>()
            .init_resource::<ShowFlags>()
            .register_type::<DrawMode>()
            .add_systems(OnEnter(EngineMode::Playing), remember_before_play)
            .add_systems(OnExit(EngineMode::Playing), put_back_after_play)
            .add_systems(Update, (show_wireframe, no_wireframe_on_effects))
            .add_systems(PostUpdate, tag_collision.after(TransformSystem::TransformPropagate));
    }
}

/// For `light_moving_objects`: the tags hold colours of collision instead.
pub(crate) fn not_drawing_collision(mode: Option<Res<DrawMode>>) -> bool {
    mode.is_none_or(|mode| *mode != DrawMode::Collision)
}

fn remember_before_play(mut commands: Commands, mode: Res<DrawMode>, show: Res<ShowFlags>) {
    commands.insert_resource(BeforePlay(*mode, *show));
}

fn put_back_after_play(mut commands: Commands, before: Option<Res<BeforePlay>>) {
    if let Some(before) = before {
        commands.insert_resource(before.0);
        commands.insert_resource(before.1);
        commands.remove_resource::<BeforePlay>();
    }
}

fn show_wireframe(mode: Res<DrawMode>, config: Option<ResMut<WireframeConfig>>) {
    if let Some(mut config) = config {
        if config.global != mode.wireframe() {
            config.global = mode.wireframe();
            config.default_color = Color::srgb(0.45, 0.62, 0.85);
        }
    }
}

/// The sky, shadows and particles aren't the level's triangles.
fn no_wireframe_on_effects(mut commands: Commands, effects: Query<Entity, (Added<Effect>, With<Mesh3d>)>) {
    for effect in &effects {
        commands.entity(effect).try_insert(NoWireframe);
    }
}

/// The picture of a simple shape something is solid as, in [`DrawMode::Collision`]: an
/// object of its own (not a part of what it shows, so nothing bakes or clicks it).
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct ShapeView;

/// The [`ShapeView`] shown for a part, and what it shows.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Shown {
    view: Entity,
    mesh: AssetId<Mesh>,
    shape: ModelCollision,
    /// The part's scale, which is in the view's mesh (as in its collider).
    scale: [u32; 3],
    code: u32,
}

/// What a part is solid as, for [`tag_collision`]: its tag's colour (0 for not solid),
/// and the simple shape it's solid as, if it is.
fn collision_code(
    part: Entity,
    left_out: bool,
    objects: &Query<(Has<NoCollision>, Has<NotSolid>, (Has<PhysicsProp>, Has<ChildOf>), Has<Character>), With<LevelObject>>,
    parents: &Query<&ChildOf>,
    solid: &SolidMeshes,
    files: &mut HashMap<Entity, Option<ModelCollision>>,
) -> (u32, ModelCollision) {
    let object = object_of(part, |e| parents.get(e).ok().map(ChildOf::parent), |e| objects.contains(e));
    let Ok((false, false, (prop, attached), false)) = objects.get(object) else { return (0, ModelCollision::None) };
    if left_out || !solid.blocks_characters(object) {
        return (0, ModelCollision::None);
    }
    let file = *files.entry(object).or_insert_with(|| solid.file_shape(object));
    // A physics object has the shape of all its parts.
    let moves = prop && !attached;
    let shape = if moves { solid.body_shape_in(part, object, file) } else { solid.shape_in(part, object, file) };
    match shape {
        ModelCollision::None => (0, shape),
        _ if moves => (COLLISION_MOVES, shape),
        _ => (COLLISION_STAYS, shape),
    }
}

/// How each part collides while playing, as `build_colliders` decides it: what's solid as
/// it's drawn gets the colour in its tag; what's solid as a simple shape (a hull, box,
/// ball or capsule, or a part made to be collision) isn't drawn and its shape is, as a
/// [`ShapeView`]. Unreal's Player Collision view.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn tag_collision(
    mut commands: Commands,
    mode: Res<DrawMode>,
    mut meshes: Query<
        (Entity, Option<&mut MeshTag>, &mut GlobalTransform, Has<SkinnedMesh>, Has<Effect>, Has<CollisionTag>, &Mesh3d, &InheritedVisibility),
        (With<MeshMaterial3d<NosMaterial>>, Without<ShapeView>),
    >,
    parts: Query<(Entity, &CollisionPart, &GlobalTransform, &InheritedVisibility), Without<Mesh3d>>,
    mut views: Query<(&mut Transform, &mut GlobalTransform, &mut Visibility, &mut MeshTag), (With<ShapeView>, Without<CollisionPart>)>,
    parents: Query<&ChildOf>,
    objects: Query<(Has<NoCollision>, Has<NotSolid>, (Has<PhysicsProp>, Has<ChildOf>), Has<Character>), With<LevelObject>>,
    solid: SolidMeshes,
    (mut assets, mut materials): (ResMut<Assets<Mesh>>, ResMut<Assets<NosMaterial>>),
    (mut shown, mut made, mut material): (Local<HashMap<Entity, Shown>>, Local<HashMap<(AssetId<Mesh>, ModelCollision, [u32; 3]), Option<Handle<Mesh>>>>, Local<Option<Handle<NosMaterial>>>),
) {
    let drawing = *mode == DrawMode::Collision;
    let mut wanted: Vec<(Entity, Handle<Mesh>, ModelCollision, u32, GlobalTransform, bool)> = Vec::new();
    let mut files = HashMap::new();
    for (entity, tag, mut transform, skinned, effect, tagged, mesh, seen) in &mut meshes {
        if !drawing {
            if tagged {
                commands.entity(entity).remove::<(MeshTag, CollisionTag)>();
                // Bevy 0.16 doesn't send the change unless something else changed too.
                transform.set_changed();
            }
            continue;
        }
        let (mut code, shape) = collision_code(entity, skinned || effect, &objects, &parents, &solid, &mut files);
        if shape.is_simple() && code != 0 {
            wanted.push((entity, mesh.0.clone(), shape, code, *transform, seen.get()));
            code = 0;
        }
        match tag {
            Some(tag) if tag.0 == code && tagged => continue,
            Some(mut tag) => tag.0 = code,
            None => {
                commands.entity(entity).try_insert(MeshTag(code));
            }
        }
        commands.entity(entity).try_insert(CollisionTag);
        transform.set_changed();
    }
    if drawing {
        for (entity, part, at, seen) in &parts {
            let (code, shape) = collision_code(entity, false, &objects, &parents, &solid, &mut files);
            if shape.is_simple() && code != 0 {
                wanted.push((entity, part.mesh.clone(), shape, code, *at, seen.get()));
            }
        }
    }
    if wanted.is_empty() && shown.is_empty() {
        made.clear();
        return;
    }
    // Shown as they are now; made again for another mesh or shape.
    let mut still = HashMap::new();
    let mut used = bevy::platform::collections::HashSet::new();
    for (of, mesh, shape, code, at, seen) in wanted {
        let place = at.compute_transform(); // as the colliders are put
        let scale = place.scale.to_array().map(f32::to_bits);
        used.insert((mesh.id(), shape, scale));
        let place = place.with_scale(Vec3::ONE);
        let visibility = if seen { Visibility::Inherited } else { Visibility::Hidden };
        let old = shown.remove(&of);
        let now = old.filter(|old| old.mesh == mesh.id() && old.shape == shape && old.scale == scale);
        if let Some(Ok((mut transform, mut global, mut was_seen, mut tag))) = now.map(|now| views.get_mut(now.view)) {
            transform.set_if_neq(place);
            global.set_if_neq(GlobalTransform::from(place));
            was_seen.set_if_neq(visibility);
            if tag.0 != code {
                tag.0 = code;
                global.set_changed(); // (as for a part's tag)
            }
            still.insert(of, Shown { code, ..now.unwrap() });
            continue;
        }
        if let Some(old) = old {
            commands.entity(old.view).try_despawn();
        }
        let view_mesh = made
            .entry((mesh.id(), shape, scale))
            .or_insert_with(|| {
                let triangles = simple_triangles(assets.get(&mesh)?, shape, Vec3::from_array(scale.map(f32::from_bits)))?;
                Some(assets.add(shape_mesh(triangles)))
            })
            .clone();
        let Some(view_mesh) = view_mesh else { continue };
        let material = material.get_or_insert_with(|| materials.add(NosMaterial::default())).clone();
        let view = commands
            .spawn((
                Name::new("Collision Shape"),
                ShapeView,
                Effect,
                NoWireframe,
                Mesh3d(view_mesh),
                MeshMaterial3d(material),
                MeshTag(code),
                place,
                GlobalTransform::from(place),
                visibility,
            ))
            .id();
        still.insert(of, Shown { view, mesh: mesh.id(), shape, scale, code });
    }
    // Gone, or no longer simple.
    for (_, old) in shown.drain() {
        commands.entity(old.view).try_despawn();
    }
    *shown = still;
    if !drawing {
        made.clear();
    } else {
        // Only the meshes wanted this frame: a scale being dragged would otherwise keep one a frame.
        made.retain(|key, _| used.contains(key));
    }
}

/// A mesh of these corners, three by three, each triangle flat.
fn shape_mesh(corners: Vec<Vec3>) -> Mesh {
    use bevy::render::{mesh::PrimitiveTopology, render_asset::RenderAssetUsages};
    let count = corners.len();
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, corners)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32, 0.0]; count])
        .with_computed_flat_normals()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{floor, run, solid, test_app_with};
    use crate::level::{spawn_object, Shape};

    #[test]
    fn names_and_numbers_go_both_ways() {
        for mode in DrawMode::ALL {
            assert_eq!(DrawMode::from_name(mode.name()), Some(mode));
            assert_eq!(DrawMode::from_index(mode.index()), Some(mode));
        }
        assert_eq!(DrawMode::from_name("lighting_only"), Some(DrawMode::LightingOnly));
        assert_eq!(DrawMode::from_name("litwireframe"), Some(DrawMode::LitWireframe));
        assert_eq!(DrawMode::from_name("light complexity"), Some(DrawMode::LightComplexity));
        assert_eq!(DrawMode::from_name("Lightmap Texels"), Some(DrawMode::LightmapTexels));
        assert_eq!(DrawMode::LightmapTexels.index(), 9, "as C++'s nos::DrawMode::LightmapTexels");
        assert_eq!(DrawMode::from_name("shiny"), None);
    }

    #[test]
    fn collision_colours_solid_and_moving_things_and_goes_away() {
        let mut app = test_app_with(60.0, DrawModePlugin);
        let ground = spawn_object(app.world_mut(), &floor());
        let mut prop = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_xyz(0.0, 2.0, 0.0));
        prop.physics = Some(PhysicsProp::default());
        let prop = spawn_object(app.world_mut(), &prop);
        let mut ghost = solid(Shape::Cuboid { size: [1.0; 3] }, Transform::from_xyz(3.0, 2.0, 0.0));
        ghost.no_collision = true;
        let ghost = spawn_object(app.world_mut(), &ghost);
        run(&mut app, 0.1);
        let tag = |app: &App, e: Entity| app.world().get::<MeshTag>(e).map(|t| t.0);
        assert_eq!([ground, prop, ghost].map(|e| tag(&app, e)), [None, None, None]);

        *app.world_mut().resource_mut::<DrawMode>() = DrawMode::Collision;
        run(&mut app, 0.1);
        let codes = [ground, prop, ghost].map(|e| tag(&app, e));
        assert_eq!(codes, [Some(COLLISION_STAYS), Some(COLLISION_MOVES), Some(0)]);

        *app.world_mut().resource_mut::<DrawMode>() = DrawMode::Lit;
        run(&mut app, 0.1);
        assert_eq!([ground, prop, ghost].map(|e| tag(&app, e)), [None, None, None]);
    }

    /// What's solid as a simple shape shows that shape, as an object of its own, instead
    /// of its triangles: a model's box, and a part made to be its collision. Not one whose
    /// file says it isn't solid, nor what characters go through.
    #[test]
    fn collision_shows_simple_shapes_as_they_are() {
        use crate::{
            collision::{CollisionFilter, ObjectCollision},
            import::{ModelImport, ModelImports},
            level::{LevelObjectData, ObjectKind},
        };
        let mut app = test_app_with(60.0, DrawModePlugin);
        let files = app.world_mut().get_resource_or_init::<ModelImports>().clone();
        let mut model = |x: f32, collision: ModelCollision, parts: &[&str], filter: Option<&str>| {
            let path = format!("{collision:?}.glb");
            files.remember(&path.clone().into(), &ModelImport { collision, ..default() });
            let mut data = LevelObjectData::new("Model", Transform::from_xyz(x, 0.0, 0.0), ObjectKind::Model { path, animated: false, autoplay: None });
            if let Some(filter) = filter {
                data.collision = ObjectCollision::filtered(filter);
            }
            let object = spawn_object(app.world_mut(), &data);
            let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(Mesh::from(Cone { radius: 1.0, height: 2.0 }));
            let material = app.world_mut().resource_mut::<Assets<NosMaterial>>().add(NosMaterial::default());
            let mut made = vec![];
            for name in [""].iter().chain(parts) {
                let part = (Name::new(name.to_string()), Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), Transform::default(), ChildOf(object));
                made.push(app.world_mut().spawn(part).id());
            }
            crate::physics::take_collision_parts(app.world_mut(), object);
            made
        };
        let boxed = model(0.0, ModelCollision::Box, &[], None);
        let parted = model(3.0, ModelCollision::Triangles, &["UCX_Cone"], None);
        let drawn = model(6.0, ModelCollision::Triangles, &[], None);
        let not_solid = model(9.0, ModelCollision::None, &["UCX_Cone"], None);
        let overlaps = model(12.0, ModelCollision::Box, &[], Some(CollisionFilter::OVERLAP_ALL));
        *app.world_mut().resource_mut::<DrawMode>() = DrawMode::Collision;
        run(&mut app, 0.1);
        let tag = |app: &App, e: Entity| app.world().get::<MeshTag>(e).map(|t| t.0);
        assert_eq!([boxed[0], parted[0], drawn[0], not_solid[0], overlaps[0]].map(|e| tag(&app, e)), [0, 0, COLLISION_STAYS, 0, 0].map(Some));
        let world = app.world_mut();
        let mut views = world.query_filtered::<(&Mesh3d, &MeshTag, &GlobalTransform), With<ShapeView>>();
        let mut views: Vec<(usize, u32, f32)> = views
            .iter(world)
            .map(|(mesh, tag, at)| (world.resource::<Assets<Mesh>>().get(&mesh.0).unwrap().count_vertices(), tag.0, at.translation().x))
            .collect();
        views.sort_by(|a, b| a.2.total_cmp(&b.2));
        // A box of 12 triangles where the model is; the cone's hull round its part.
        assert_eq!(views.iter().map(|(_, tag, x)| (*tag, *x)).collect::<Vec<_>>(), [(COLLISION_STAYS, 0.0), (COLLISION_STAYS, 3.0)]);
        assert!(views[0].0 == 36 && views[1].0 > 36, "{views:?}");

        // Moved, it goes along; and away with the Collision view mode.
        app.world_mut().get_mut::<Transform>(boxed[0]).unwrap().translation.z = 2.0;
        run(&mut app, 0.1);
        let world = app.world_mut();
        let mut views = world.query_filtered::<&GlobalTransform, With<ShapeView>>();
        assert!(views.iter(world).any(|at| at.translation() == Vec3::new(0.0, 0.0, 2.0)));
        // Scaled again and again, as by a drag: no mesh kept for each scale it was.
        let meshes = |app: &App| app.world().resource::<Assets<Mesh>>().len();
        let before = meshes(&app);
        for step in 1..=6 {
            app.world_mut().get_mut::<Transform>(boxed[0]).unwrap().scale = Vec3::splat(1.0 + step as f32 * 0.1);
            run(&mut app, 0.05);
        }
        assert!(meshes(&app) <= before + 1, "{} meshes, {before} before", meshes(&app));
        *app.world_mut().resource_mut::<DrawMode>() = DrawMode::Lit;
        run(&mut app, 0.1);
        let world = app.world_mut();
        assert_eq!(world.query_filtered::<(), With<ShapeView>>().iter(world).count(), 0);
        assert_eq!(tag(&app, boxed[0]), None);
    }

    #[test]
    fn what_play_changes_is_put_back() {
        // Starts playing.
        let mut app = test_app_with(60.0, DrawModePlugin);
        *app.world_mut().resource_mut::<DrawMode>() = DrawMode::Unlit;
        run(&mut app, 0.05);
        *app.world_mut().resource_mut::<DrawMode>() = DrawMode::Wireframe;
        app.world_mut().resource_mut::<ShowFlags>().fog = false;
        app.world_mut().resource_mut::<NextState<EngineMode>>().set(EngineMode::Editing);
        run(&mut app, 0.05);
        assert_eq!(*app.world().resource::<DrawMode>(), DrawMode::Unlit);
        assert!(app.world().resource::<ShowFlags>().fog);
    }
}
