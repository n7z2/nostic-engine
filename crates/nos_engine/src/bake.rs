//! In-engine vertex lighting baker.
//!
//! For every vertex of every [`StaticGeometry`] mesh it computes
//! ambient (with ray-traced AO) + sun (with shadow ray) + every
//! `Baked`/`Both` light of its Light groups (with shadow ray), and writes the result into
//! the mesh's `COLOR_0` attribute. [`crate::render::NosMaterial`] then uses
//! the vertex colour as lighting. This is exactly how a lot of PS2 games
//! stored their lighting.
//!
//! In the editor the bake runs in the background ([`LightingBuild`],
//! [`BakeSettings::in_background`]), as Unreal builds lighting: the level is
//! taken as it is when the bake starts, the light is worked out on a thread of
//! its own while the frames go on, and the light it had stays until the new
//! arrives. A bake asked for while one runs drops that one. A game waits for
//! the light instead, as a level opens.
//!
//! Only for per-vertex lighting ([`crate::render::lighting`]): while the
//! picture is lit per pixel a bake asked for waits, and runs once it's lit per
//! vertex again.
//!
//! The sun and ambient light are baked as they are at the sky's time of day, if
//! it has one ([`crate::render::time_of_day`]), and stay so until the next bake.
//!
//! Tip: vertex lighting needs vertices! Subdivide floors / walls in Blender
//! (or use `.subdivisions()` on primitives) where you want shadow detail.

use std::{
    ops::Range,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use avian3d::parry::{
    math::Point,
    query::{visitors::RayIntersectionsVisitor, Ray, RayCast},
    shape::{FeatureId, TriMesh},
};
use bevy::{
    ecs::system::SystemParam,
    math::Affine3A,
    platform::collections::HashMap,
    prelude::*,
    render::{
        mesh::{Indices, VertexAttributeValues},
        primitives::Aabb,
        render_resource::TextureFormat,
    },
    tasks::{TaskPool, TaskPoolBuilder},
};

use crate::copies::{casts_baked_shadow, ModelCopy};
use crate::level::{LevelObject, ObjectComponent};
use crate::lightmap::{LightmapBuild, Lightmapped};
use crate::physics::{has_parts, own_parts, parts_of, NotParts};
use crate::render::{
    lighting::{self, casts_shadow, ActiveLightingMethod, CastsNoShadow},
    light_groups::{LightGroups, ObjectGroups},
    linear_rgb,
    texture_layers::{self, OwnMesh},
    time_of_day::EnvironmentNow,
    wind::Sways,
    Lamp, LightMobility, NosMaterial, NosPointLight,
};

pub struct BakePlugin;

impl Plugin for BakePlugin {
    fn build(&self, app: &mut App) {
        app.add_event::<BakeLightingRequest>()
            .init_resource::<BakeSettings>()
            .init_resource::<BakeReport>()
            .init_resource::<BakeCountdown>()
            .init_resource::<LightingBuild>()
            .add_systems(Startup, bake_on_startup)
            .register_type::<StaticGeometry>()
            .add_systems(
                Update,
                (propagate_static_flag, bake_countdown, bake_vertex_lighting).chain(),
            );
    }
}

/// Marks geometry as static: it receives baked lighting and casts baked
/// shadows. Put it on a glTF scene root and it propagates to every mesh, but not
/// to many copies of one ([`ModelCopy`]), which are lit by themselves.
#[derive(Component, Default, Clone, Copy, Reflect)]
pub struct StaticGeometry;

/// Send this event to (re)bake all static geometry.
#[derive(Event, Default, Clone, Copy)]
pub struct BakeLightingRequest;

#[derive(Resource, Clone, Debug)]
pub struct BakeSettings {
    /// Hemisphere rays per vertex for ambient occlusion (0 = off).
    pub ao_samples: u32,
    pub ao_distance: f32,
    pub ao_strength: f32,
    /// Offset along the normal to avoid self shadowing.
    pub shadow_bias: f32,
    /// Shadow rays per vertex and light. They start spread around the vertex
    /// and end spread over the lamp, which gives soft edges instead of spikes.
    pub shadow_samples: u32,
    /// How far around a vertex they start, in metres: about the distance
    /// between vertices.
    pub shadow_spread: f32,
    /// Rays per vertex to collect light reflected by other surfaces (0 = off).
    pub bounce_samples: u32,
    /// 1 is realistic; more fills dark corners.
    pub bounce_strength: f32,
    /// Size of the lamps, in metres. Larger is softer.
    pub light_radius: f32,
    /// Lightmaps' texels to a metre of what they're on, where the engine lays
    /// out a model's lightmap UVs; fewer on an object that would need more than
    /// [`crate::lightmap::MOST_RESOLUTION`] across ([`crate::lightmap`]). The
    /// project's Lightmap Resolution, copied in as it changes; an object's own
    /// ([`crate::lightmap::LightmapResolution`]) takes its place.
    pub lightmap_texels_per_metre: f32,
    /// Metres between the light probes baked with lightmaps, which light what
    /// moves per pixel; further apart in a level that would need too many
    /// ([`crate::lightmap`]). Unreal: Volumetric Lightmap Detail Cell Size.
    pub light_probe_spacing: f32,
    pub bake_on_startup: bool,
    /// Bake while the frames go on, the light it had kept until the new
    /// arrives ([`LightingBuild`]): the editor's way. Off (a game's), the frame
    /// that asks waits for the light, so nothing is ever shown unlit.
    pub in_background: bool,
}

impl Default for BakeSettings {
    fn default() -> Self {
        Self {
            ao_samples: 12,
            ao_distance: 2.0,
            ao_strength: 0.8,
            shadow_bias: 0.02,
            shadow_samples: 24,
            shadow_spread: 0.18,
            light_radius: 0.1,
            lightmap_texels_per_metre: 16.0,
            light_probe_spacing: 1.0,
            bounce_samples: 64,
            bounce_strength: 1.0,
            bake_on_startup: true,
            in_background: false,
        }
    }
}

#[derive(Resource, Default, Clone, Debug)]
pub struct BakeReport {
    pub meshes: usize,
    pub vertices: usize,
    pub millis: f32,
}

/// Removes [`StaticGeometry`] from an object and everything it spread to.
pub fn clear_static(world: &mut World, root: Entity) {
    for part in own_parts(world, root) {
        if let Ok(mut part) = world.get_entity_mut(part) {
            part.remove::<StaticGeometry>();
        }
    }
}

fn propagate_static_flag(
    mut commands: Commands,
    new_static: Query<Entity, Added<StaticGeometry>>,
    new_meshes: Query<Entity, (Added<Mesh3d>, Without<StaticGeometry>, Without<ModelCopy>)>,
    children: Query<&Children>,
    parents: Query<&ChildOf>,
    statics: Query<(), With<StaticGeometry>>,
    meshes: Query<(), (With<Mesh3d>, Without<ModelCopy>)>,
    objects: Query<(), With<LevelObject>>,
) {
    // (What's attached to something Static isn't Static by that.)
    for root in &new_static {
        let own = parts_of(root, |e| children.get(e).map(|c| c.to_vec()).unwrap_or_default(), |e| objects.contains(e));
        for d in own {
            if meshes.contains(d) && !statics.contains(d) {
                commands.entity(d).insert(StaticGeometry);
            }
        }
    }
    // Meshes that appear later (glTF scenes spawn asynchronously).
    for e in &new_meshes {
        let mut current = e;
        while let Some(parent) = parents.get(current).ok().filter(|_| !objects.contains(current)) {
            current = parent.parent();
            if statics.contains(current) {
                commands.entity(e).insert(StaticGeometry);
                break;
            }
        }
    }
}

/// Requests a bake after N frames (transforms and AABBs of freshly spawned
/// geometry need a couple of frames to exist), counted from when all static
/// models have loaded. Set by startup and by the
/// level loader.
#[derive(Resource, Default, Debug)]
pub struct BakeCountdown(pub Option<u32>);

fn bake_on_startup(settings: Res<BakeSettings>, mut countdown: ResMut<BakeCountdown>) {
    if settings.bake_on_startup {
        countdown.0 = Some(3);
    }
}

fn bake_countdown(
    mut countdown: ResMut<BakeCountdown>,
    mut requests: EventWriter<BakeLightingRequest>,
    // Static objects' models, and model components (of a Static object: `statics`).
    models: Query<(&SceneRoot, Option<&Children>, Option<&ChildOf>, Has<ObjectComponent>), Or<(With<StaticGeometry>, With<ObjectComponent>)>>,
    statics: Query<(), With<StaticGeometry>>,
    not_parts: Query<(), NotParts>,
    // What a component is on: its object, or another of its components.
    on: Query<&ChildOf, With<ObjectComponent>>,
    materials: Query<&MeshMaterial3d<NosMaterial>, With<StaticGeometry>>,
    assets: Res<Assets<NosMaterial>>,
    server: Res<AssetServer>,
    material_files: Option<Res<crate::material::MaterialFiles>>,
) {
    // Objects' material files: what they show.
    if countdown.0.is_some() && material_files.is_some_and(|files| files.is_loading(&server)) {
        return;
    }
    let failed = |model: &SceneRoot| {
        server.get_load_state(&model.0).is_some_and(|s| s.is_failed())
    };
    let loading = |(model, children, owner, component): (&SceneRoot, Option<&Children>, Option<&ChildOf>, bool)| {
        let owner = owner.and_then(|owner| {
            let up = |e: Entity| on.get(e).ok().map(ChildOf::parent);
            crate::level::components::owner_by(owner.parent(), up, |e| on.contains(e))
        });
        let of_static = !component || owner.is_some_and(|owner| statics.contains(owner));
        of_static && !has_parts(children, |e| not_parts.contains(e)) && !failed(model)
    };
    if countdown.0.is_some() && models.iter().any(loading) {
        return;
    }
    // Their colour is needed for reflected light.
    let texture_loading = |material: &MeshMaterial3d<NosMaterial>| {
        let Some(material) = assets.get(&material.0) else { return false };
        let layers = material.layers.iter().flat_map(|l| l.textures.iter().chain([&l.mask]));
        layers.chain([&material.texture]).flatten().any(|t| server.get_load_state(t).is_some_and(|s| s.is_loading()))
    };
    if countdown.0.is_some() && materials.iter().any(texture_loading) {
        return;
    }
    match countdown.0 {
        Some(0) => {
            requests.write(BakeLightingRequest);
            countdown.0 = None;
        }
        Some(n) => countdown.0 = Some(n - 1),
        None => {}
    }
}

/// Every static triangle in the level, for asking whether something is in the
/// way. Exists after the first bake.
#[derive(Resource)]
pub struct StaticOccluders {
    mesh: Option<TriMesh>,
    /// Those of objects that cast shadows, when some don't
    /// ([`CastsNoShadow`]): what's in the way of light. `None`: all of `mesh`.
    blockers: Option<Option<TriMesh>>,
    /// Light each vertex gives off again, in the order of `mesh`.
    bounced: Vec<Vec3>,
    /// Which of `blockers`' triangles are each copy's ([`ModelCopy`]). Copies
    /// stop light but aren't in `mesh`: what they'd give back isn't worked out.
    copies: HashMap<Entity, Range<u32>>,
}

impl StaticOccluders {
    /// Every one of `objects` stops light.
    #[cfg(test)]
    pub(crate) fn new<'a>(objects: impl Iterator<Item = (&'a Mesh, Affine3A)>) -> Self {
        Self { mesh: Self::tri_mesh(objects), blockers: None, bounced: Vec::new(), copies: default() }
    }

    /// Those of `objects` marked true stop light; all of them are seen and give
    /// bounced light. `copies` stop light too, and each knows which of it is its
    /// own ([`StaticOccluders::own`]); all meshes of one come after each other.
    pub(crate) fn with_blockers<'a>(
        objects: impl Iterator<Item = (&'a Mesh, Affine3A, bool)>,
        copies: impl Iterator<Item = (Entity, &'a Mesh, Affine3A)>,
    ) -> Self {
        let objects: Vec<_> = objects.collect();
        let copies: Vec<_> = copies.collect();
        let all = Self::tri_mesh(objects.iter().map(|(mesh, affine, _)| (*mesh, *affine)));
        let mut own: HashMap<Entity, Range<u32>> = default();
        let blockers = (!copies.is_empty() || !objects.iter().all(|(.., blocks)| *blocks)).then(|| {
            let blocking = objects.iter().filter(|(.., blocks)| *blocks).map(|(mesh, affine, _)| (*mesh, *affine));
            let mut first = blocking.clone().map(|(mesh, _)| triangle_count(mesh)).sum::<u32>();
            for (copy, mesh, _) in &copies {
                let end = first + triangle_count(mesh);
                own.entry(*copy).or_insert(first..end).end = end;
                first = end;
            }
            Self::tri_mesh(blocking.chain(copies.iter().map(|(_, mesh, affine)| (*mesh, *affine))))
        });
        Self { mesh: all, blockers, bounced: Vec::new(), copies: own }
    }

    fn tri_mesh<'a>(objects: impl Iterator<Item = (&'a Mesh, Affine3A)>) -> Option<TriMesh> {
        let (mut points, mut triangles) = (vec![], vec![]);
        for (mesh, affine) in objects {
            let Some(VertexAttributeValues::Float32x3(positions)) =
                mesh.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                continue;
            };
            let first = points.len() as u32;
            points.extend(
                positions
                    .iter()
                    .map(|p| Point::from(affine.transform_point3(Vec3::from(*p)).to_array())),
            );
            triangles.extend(triangles_of(mesh, positions.len()).map(|t| t.map(|i| i + first)));
        }
        // `TriMesh` doesn't allow an empty one.
        (!triangles.is_empty()).then(|| TriMesh::new(points, triangles))
    }

    /// A copy's own triangles among what stops light, if it casts shadows.
    pub(crate) fn own(&self, copy: Entity) -> Option<&Range<u32>> {
        self.copies.get(&copy)
    }

    /// [`StaticOccluders::hit_within`], without the triangles that are its `own`.
    pub(crate) fn hit_within_but(&self, origin: Vec3, dir: Vec3, max_distance: f32, own: Option<&Range<u32>>) -> bool {
        let (Some(own), Some(Some(blockers))) = (own, &self.blockers) else {
            return self.hit_within(origin, dir, max_distance);
        };
        let ray = Ray::new(origin.to_array().into(), dir.to_array().into());
        let mut hit = false;
        let mut reached = |triangle: &u32| {
            hit = !own.contains(triangle) && blockers.triangle(*triangle).intersects_local_ray(&ray, max_distance);
            !hit
        };
        blockers.qbvh().traverse_depth_first(&mut RayIntersectionsVisitor::new(&ray, max_distance, &mut reached));
        hit
    }

    /// Whether something that casts shadows is within `max_distance` along `dir`.
    pub fn hit_within(&self, origin: Vec3, dir: Vec3, max_distance: f32) -> bool {
        let ray = Ray::new(origin.to_array().into(), dir.to_array().into());
        let blockers = match &self.blockers {
            Some(some) => some.as_ref(),
            None => self.mesh.as_ref(),
        };
        blockers.is_some_and(|mesh| mesh.intersects_local_ray(&ray, max_distance))
    }

    /// What each vertex gives off again ([`StaticOccluders::bounced_light`]), in the
    /// order of the objects it was made from, as [`surface_points`] gives them.
    pub(crate) fn set_bounced(&mut self, bounced: Vec<Vec3>) {
        self.bounced = bounced;
    }

    /// Whether `at` is inside something: more of the six ways along the axes
    /// first meet the back of a surface than its front (under a floor, in a wall
    /// or a box), so light found there is no light of the room's.
    pub(crate) fn is_inside(&self, at: Vec3) -> bool {
        let Some(mesh) = self.mesh.as_ref() else { return false };
        let (mut backs, mut fronts) = (0, 0);
        for dir in [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z] {
            let ray = Ray::new(at.to_array().into(), dir.to_array().into());
            let Some(hit) = mesh.cast_local_ray_and_get_normal(&ray, 1.0e4, false) else { continue };
            // Back sides are numbered after all the front ones.
            match hit.feature {
                FeatureId::Face(face) if (face as usize) < mesh.indices().len() => fronts += 1,
                _ => backs += 1,
            }
        }
        backs > fronts
    }

    /// The first surface along `dir` from `origin`: `None` if there's only sky,
    /// `Some(None)` if it's the back of one, else which triangle it is (counted
    /// over all the objects', in their order) and the point on it.
    pub(crate) fn first_front(&self, origin: Vec3, dir: Vec3) -> Option<Option<(u32, Vec3)>> {
        let mesh = self.mesh.as_ref()?;
        let ray = Ray::new(origin.to_array().into(), dir.to_array().into());
        let hit = mesh.cast_local_ray_and_get_normal(&ray, 1.0e4, false)?;
        // Back sides are numbered after all the front ones.
        let FeatureId::Face(face) = hit.feature else { return Some(None) };
        Some(((face as usize) < mesh.indices().len()).then(|| (face, origin + dir * hit.time_of_impact)))
    }

    /// Where triangle `i`'s corners are (counted as [`StaticOccluders::first_front`]
    /// counts them).
    pub(crate) fn corners_of(&self, i: u32) -> Option<[Vec3; 3]> {
        let mesh = self.mesh.as_ref()?;
        let corners = mesh.indices().get(i as usize)?;
        Some(corners.map(|c| {
            let p = mesh.vertices()[c as usize];
            Vec3::new(p.x, p.y, p.z)
        }))
    }

    /// What triangle `i` gives back: its corners' bounced light, averaged.
    pub(crate) fn given_back_by(&self, i: u32) -> Vec3 {
        let Some(triangle) = self.mesh.as_ref().and_then(|mesh| mesh.indices().get(i as usize)) else { return Vec3::ZERO };
        let at = |i: u32| self.bounced.get(i as usize).copied().unwrap_or_default();
        (at(triangle[0]) + at(triangle[1]) + at(triangle[2])) / 3.0
    }

    /// Light coming from direction `dir` off the first surface there, or `None`
    /// if there's only sky.
    pub fn bounced_light(&self, origin: Vec3, dir: Vec3) -> Option<Vec3> {
        let mesh = self.mesh.as_ref()?;
        let ray = Ray::new(origin.to_array().into(), dir.to_array().into());
        let hit = mesh.cast_local_ray_and_get_normal(&ray, 1.0e4, false)?;
        let FeatureId::Face(face) = hit.feature else {
            return Some(Vec3::ZERO);
        };
        // Back sides are numbered after all the front ones: nothing to see.
        let Some(triangle) = mesh.indices().get(face as usize) else {
            return Some(Vec3::ZERO);
        };
        let at = |i: u32| self.bounced.get(i as usize).copied().unwrap_or_default();
        Some((at(triangle[0]) + at(triangle[1]) + at(triangle[2])) / 3.0)
    }
}

/// How many triangles of a mesh [`StaticOccluders::tri_mesh`] takes.
fn triangle_count(mesh: &Mesh) -> u32 {
    match mesh.attribute(Mesh::ATTRIBUTE_POSITION) {
        Some(VertexAttributeValues::Float32x3(positions)) => triangles_of(mesh, positions.len()).count() as u32,
        _ => 0,
    }
}

pub(crate) fn triangles_of(mesh: &Mesh, vertices: usize) -> impl Iterator<Item = [u32; 3]> {
    let indices: Vec<u32> = match mesh.indices() {
        Some(indices) => indices.iter().map(|i| i as u32).collect(),
        None => (0..vertices as u32).collect(),
    };
    (0..indices.len() / 3).map(move |t| [indices[t * 3], indices[t * 3 + 1], indices[t * 3 + 2]])
}

/// For each vertex, a small step towards the middle of its triangles. Vertices
/// on the rim of a wall touch the ceiling, or lie inside it, and would see
/// light from the other side.
fn steps_inward(positions: &[Vec3], triangles: impl Iterator<Item = [u32; 3]>) -> Vec<Vec3> {
    let mut steps = vec![(Vec3::ZERO, 0.0); positions.len()];
    for triangle in triangles {
        let corners = triangle.map(|i| positions[i as usize]);
        let middle = (corners[0] + corners[1] + corners[2]) / 3.0;
        for (i, corner) in triangle.into_iter().zip(corners) {
            let step = &mut steps[i as usize];
            *step = (step.0 + middle - corner, step.1 + 1.0);
        }
    }
    steps
        .into_iter()
        .map(|(sum, count)| (sum / f32::max(count, 1.0)).clamp_length_max(0.04))
        .collect()
}

/// Where a mesh's vertices are lit from, where `affine` puts it: each a little
/// towards the middle of its triangles ([`steps_inward`]) and `bias` off the
/// surface, with the way it faces; and its normals as they are. `None` for a mesh
/// without positions.
pub(crate) fn surface_points(mesh: &Mesh, affine: &Affine3A, bias: f32) -> Option<(Vec<[f32; 3]>, Vec<(Vec3, Vec3)>)> {
    let Some(VertexAttributeValues::Float32x3(positions)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
        return None;
    };
    let normals = match mesh.attribute(Mesh::ATTRIBUTE_NORMAL) {
        Some(VertexAttributeValues::Float32x3(n)) => n.clone(),
        _ => vec![[0.0, 1.0, 0.0]; positions.len()],
    };
    let world: Vec<Vec3> = positions.iter().map(|p| affine.transform_point3(Vec3::from(*p))).collect();
    let steps = steps_inward(&world, triangles_of(mesh, world.len()));
    let vertices = world
        .into_iter()
        .zip(steps)
        .zip(&normals)
        .map(|((at, step), n)| {
            let normal = affine.matrix3.mul_vec3(Vec3::from(*n)).try_normalize().unwrap_or(Vec3::Y);
            (at + step + normal * bias, normal)
        })
        .collect();
    Some((normals, vertices))
}

/// Cosine-weighted hemisphere directions (z = up) on a Fibonacci spiral.
pub(crate) fn hemisphere_dirs(n: u32) -> Vec<Vec3> {
    (0..n)
        .map(|i| {
            let u = (i as f32 + 0.5) / n as f32;
            let phi = i as f32 * 2.399_963; // golden angle
            let r = u.sqrt();
            Vec3::new(r * phi.cos(), r * phi.sin(), (1.0 - u).sqrt())
        })
        .collect()
}

/// Points spread evenly over a disc of radius 1.
pub(crate) fn disc(n: u32) -> Vec<Vec2> {
    (0..n)
        .map(|i| {
            let (sin, cos) = (i as f32 * 2.399_963).sin_cos(); // golden angle
            Vec2::new(cos, sin) * ((i as f32 + 0.5) / n as f32).sqrt()
        })
        .collect()
}

/// Cuts each square of a grid along its shadow's edge instead of across it,
/// which would show as a spike. `light` is the brightness of each vertex.
fn turn_diagonals(mesh: &mut Mesh, light: &[f32], normals: &[[f32; 3]]) {
    let Some(Indices::U32(indices)) = mesh.indices_mut() else {
        return;
    };
    for square in indices.chunks_exact_mut(6) {
        let [a, b, c, a2, c2, d] = *square else { continue };
        let flat = [b, c, d].iter().all(|i| normals[*i as usize] == normals[a as usize]);
        if a != a2 || c != c2 || !flat {
            continue; // not the two halves of a square
        }
        let difference = |i: u32, j: u32| (light[i as usize] - light[j as usize]).abs();
        if difference(b, d) < difference(a, c) {
            square.copy_from_slice(&[a, b, d, b, c, d]);
        }
    }
}

/// Light is baked into the mesh it shows: its vertex colours are that light.
#[derive(Component)]
pub(crate) struct LightBaked;

/// The average of a picture's pixels, sRGB, if it's known.
fn average_pixel(image: Option<&Handle<Image>>, images: &Assets<Image>) -> Option<[u8; 4]> {
    let image = images.get(image?)?;
    let data = image.data.as_ref()?;
    // The last mipmap is a single pixel.
    if image.texture_descriptor.mip_level_count > 1 {
        return data.last_chunk::<4>().copied();
    }
    // One without (its import settings, or the project's): of at most 4096 of its
    // pixels, spread over it.
    let UVec2 { x, y } = image.size();
    let readable = matches!(image.texture_descriptor.format, TextureFormat::Rgba8UnormSrgb | TextureFormat::Rgba8Unorm);
    if !readable || data.len() != (x * y * 4) as usize || data.is_empty() {
        return None;
    }
    let (rows, columns) = (y.min(64), x.min(64));
    let mut sum = [0.0; 4];
    for row in 0..rows {
        for column in 0..columns {
            let at = ((row * y / rows * x + column * x / columns) * 4) as usize;
            for (sum, value) in sum.iter_mut().zip(&data[at..at + 4]) {
                *sum += (*value as f32 / 255.0).powf(2.2);
            }
        }
    }
    let count = (rows * columns) as f32;
    Some(sum.map(|sum| ((sum / count).powf(1.0 / 2.2) * 255.0).round() as u8))
}

/// Average colour of a material, linear: one for the whole mesh, or with texture
/// layers painted on it, one for each vertex.
fn average_colors(material: &NosMaterial, mesh: &Mesh, images: &Assets<Image>) -> Vec<Vec3> {
    let average = |texture: Option<&Handle<Image>>| {
        average_pixel(texture, images).map_or(Vec3::ONE, |p| linear_rgb(Color::srgb_u8(p[0], p[1], p[2])))
    };
    let (tint, own) = (linear_rgb(material.base_color), average(material.texture.as_ref()));
    let Some(layers) = &material.layers else { return vec![tint * own] };
    let painted = layers.textures.each_ref().map(|t| average(t.as_ref()));
    let blended = |weights: [u8; 4]| {
        let shares = texture_layers::shares(Vec3::new(weights[0] as f32, weights[1] as f32, weights[2] as f32) / 255.0, layers);
        let over: Vec3 = (0..painted.len()).map(|i| painted[i] * shares[i]).sum();
        tint * (own * (1.0 - shares.element_sum()) + over)
    };
    if layers.mask.is_some() {
        return vec![blended(average_pixel(layers.mask.as_ref(), images).unwrap_or_default())];
    }
    match mesh.attribute(texture_layers::PAINTED_WEIGHTS) {
        Some(VertexAttributeValues::Unorm8x4(weights)) => weights.iter().copied().map(blended).collect(),
        _ => vec![tint * own],
    }
}

/// The lighting bake, Build > Bake Lighting's and the one after each edit to
/// what's static. With [`BakeSettings::in_background`] (the editor) it runs on
/// a thread of its own ("lighting bake", its per-vertex work on the compute
/// pool), and the light there was stays until the new arrives. A bake asked for
/// while one runs drops that one: the newest edit wins. Unreal: building
/// lighting in the background, with its progress shown (`FStaticLightingManager`).
#[derive(Resource, Default)]
pub struct LightingBuild {
    job: Option<BakeJob<BakeOutput>>,
    /// Asked for and not started: it waits while the picture is lit per pixel.
    asked: bool,
    /// How many bakes failed (the light stayed as it was), for whoever says so.
    pub failures: u32,
}

impl LightingBuild {
    /// Whether light is being baked now.
    pub fn is_running(&self) -> bool {
        self.job.is_some()
    }

    /// How far the running bake is, from 0 to 1.
    pub fn progress(&self) -> Option<f32> {
        self.job.as_ref().map(|job| job.progress.fraction())
    }

    /// How long the running bake has taken so far.
    pub fn running_for(&self) -> Option<Duration> {
        self.job.as_ref().map(|job| job.started.elapsed())
    }

    /// Drops the bake running and one asked for: the level they were for has
    /// gone (another opened), so their light never lands.
    pub fn drop_bake(&mut self) {
        (self.job, self.asked) = (None, false);
    }
}

/// Whether the level's baked light is still to come: a bake counted down to
/// ([`BakeCountdown`]) or running ([`LightingBuild`], or lightmaps':
/// [`LightmapBuild`]). A picture taken by a hidden run waits while it's busy.
#[derive(SystemParam)]
pub struct BakeStatus<'w> {
    countdown: Option<Res<'w, BakeCountdown>>,
    build: Option<Res<'w, LightingBuild>>,
    lightmaps: Option<Res<'w, LightmapBuild>>,
}

impl BakeStatus<'_> {
    pub fn is_busy(&self) -> bool {
        let counting = self.countdown.as_ref().is_some_and(|countdown| countdown.0.is_some());
        let lightmaps = self.lightmaps.as_ref().is_some_and(|build| build.is_running());
        counting || lightmaps || self.build.as_ref().is_some_and(|build| build.is_running())
    }

    /// Whether a picture due now waits for the light: while it's busy, and for
    /// at most [`LIGHT_WAIT`] from when it was first due (`due`, kept by the
    /// caller), so a model that never loads doesn't hold it for ever.
    pub fn holds_picture(&self, due: &mut Option<Instant>) -> bool {
        if !self.is_busy() {
            return false;
        }
        if due.get_or_insert_with(Instant::now).elapsed() < LIGHT_WAIT {
            return true;
        }
        warn!("The picture is taken without waiting longer for the light to be baked");
        false
    }
}

/// How long a picture waits for the light at most ([`BakeStatus::holds_picture`]).
pub const LIGHT_WAIT: Duration = Duration::from_secs(60);

/// How far a bake is, shared with its work in the background.
#[derive(Default)]
pub(crate) struct BakeProgress {
    /// Points worked out (vertices, each once for each of the two passes; or
    /// a lightmap's texels).
    pub(crate) done: AtomicUsize,
    /// How many there are: known as it starts, or once the work has counted them.
    total: AtomicUsize,
    /// A newer bake replaced it: the work stops.
    dropped: AtomicBool,
}

impl BakeProgress {
    pub(crate) fn new(total: usize) -> Self {
        Self { total: AtomicUsize::new(total), ..default() }
    }

    /// How many points there are, once counted.
    pub(crate) fn set_total(&self, total: usize) {
        self.total.store(total, Ordering::Relaxed);
    }

    pub(crate) fn fraction(&self) -> f32 {
        match self.total.load(Ordering::Relaxed) {
            0 => 1.0,
            total => (self.done.load(Ordering::Relaxed) as f32 / total as f32).min(1.0),
        }
    }

    pub(crate) fn is_dropped(&self) -> bool {
        self.dropped.load(Ordering::Relaxed)
    }
}

/// How a bake ended.
pub(crate) enum BakeEnd<T> {
    Baked(T),
    /// It panicked: the light stays as it was.
    Failed,
}

/// A bake running on its own thread, giving a `T` (the vertex bake's
/// [`BakeOutput`], or lightmaps: [`crate::lightmap`]). Dropping it stops its work.
pub(crate) struct BakeJob<T> {
    /// Filled by the thread when it's done, taken by whoever started it.
    end: Arc<std::sync::Mutex<Option<BakeEnd<T>>>>,
    pub(crate) progress: Arc<BakeProgress>,
    pub(crate) started: Instant,
}

impl BakeJob<BakeOutput> {
    fn start(input: BakeInput) -> Self {
        let total = input.vertices_to_do();
        Self::run("Light bake (vertices)", total, move |progress| bake(input, progress))
    }
}

impl<T: Send + 'static> BakeJob<T> {
    /// Does `work` on a thread of its own, not one of Bevy's pools (the async
    /// compute pool compiles shaders, and may have one thread): a job called
    /// `name` in the Profiler.
    pub(crate) fn run(name: &'static str, total: usize, work: impl FnOnce(&BakeProgress) -> Option<T> + Send + 'static) -> Self {
        let progress = Arc::new(BakeProgress::new(total));
        let end = Arc::new(std::sync::Mutex::new(None));
        let (working, ending) = (progress.clone(), end.clone());
        let finish = move |ended: BakeEnd<T>| *ending.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(ended);
        let thread = std::thread::Builder::new().name("lighting bake".into()).spawn(move || {
            // It works on the bake's threads too ([`bake_pool`]).
            behind_the_frame();
            let started = Instant::now();
            let worked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&working)));
            crate::frame_timing::add_part(crate::frame_timing::PartKind::Job, name, started.elapsed());
            match worked {
                Ok(Some(output)) => finish(BakeEnd::Baked(output)),
                // Dropped: nobody waits for it.
                Ok(None) => {}
                Err(_) => finish(BakeEnd::Failed),
            }
        });
        if let Err(error) = thread {
            error!("Can't start baking the lighting: {error}");
            *end.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(BakeEnd::Failed);
        }
        Self { end, progress, started: Instant::now() }
    }

    /// How it ended, once it has.
    pub(crate) fn take_end(&self) -> Option<BakeEnd<T>> {
        self.end.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take()
    }
}

impl<T> Drop for BakeJob<T> {
    fn drop(&mut self) {
        self.progress.dropped.store(true, Ordering::Relaxed);
    }
}

/// One mesh to bake, as it was when the bake started.
pub(crate) struct SurfaceInput {
    pub(crate) entity: Entity,
    /// The mesh it showed: the light goes only onto an object still showing it.
    shown: AssetId<Mesh>,
    pub(crate) mesh: Arc<Mesh>,
    pub(crate) affine: Affine3A,
    /// Whether it stops light ([`CastsNoShadow`]).
    pub(crate) blocks: bool,
    /// Which lamps light it. It's in the way of all of them.
    pub(crate) groups: LightGroups,
    /// Of each vertex, or one for all ([`average_colors`]).
    pub(crate) colors: Vec<Vec3>,
    /// Whether light shows on it: its material isn't unlit, nor lit by a light
    /// of its own (a lightmap only for those).
    pub(crate) lit: bool,
    /// Its lightmap's texels a metre where its object has its own
    /// ([`crate::lightmap::LightmapResolution`]); `None` for the bake's. Filled in by
    /// the lightmap bake.
    pub(crate) lightmap_texels: Option<f32>,
    /// What of it, but its place and shape, changes what's baked
    /// ([`StaticScene::look_of`]): to know it changed since.
    pub(crate) look: u64,
}

impl SurfaceInput {
    /// [`Self::look`] with the texels a metre its lightmap is made at (its own,
    /// else `settings`'): what a lightmap bake keeps of how it looked.
    pub(crate) fn look_with(&self, settings: &BakeSettings) -> u64 {
        look_with_texels(self.look, self.lightmap_texels.unwrap_or(settings.lightmap_texels_per_metre))
    }
}

/// A surface's look ([`StaticScene::look_of`]) with the texels a metre its
/// lightmap is made at.
pub(crate) fn look_with_texels(look: u64, texels: f32) -> u64 {
    hash_of([look, u64::from(texels.to_bits())].into_iter())
}

#[cfg(test)]
impl SurfaceInput {
    /// A white surface in group 1 that stops light and shows it.
    pub(crate) fn for_test(entity: Entity, mesh: Arc<Mesh>, affine: Affine3A) -> Self {
        Self { entity, shown: AssetId::default(), mesh, affine, blocks: true, groups: default(), colors: vec![Vec3::ONE], lit: true, lightmap_texels: None, look: 0 }
    }
}

/// Copies in the way of light ([`crate::copies`]): each copy, a mesh of it and
/// where, all meshes of one after each other.
pub(crate) type Shading = Vec<(Entity, Arc<Mesh>, Affine3A)>;

/// What's static in the level, as a bake takes it as it starts: the meshes of
/// [`StaticGeometry`] and the copies that stop light.
#[derive(SystemParam)]
pub(crate) struct StaticScene<'w, 's> {
    meshes: Res<'w, Assets<Mesh>>,
    materials: Res<'w, Assets<NosMaterial>>,
    images: Res<'w, Assets<Image>>,
    statics: Query<'w, 's, (Entity, &'static Mesh3d, &'static GlobalTransform, Option<&'static MeshMaterial3d<NosMaterial>>), With<StaticGeometry>>,
    switched_off: Query<'w, 's, (), With<CastsNoShadow>>,
    parents: Query<'w, 's, &'static ChildOf>,
    #[allow(clippy::type_complexity)]
    copies: Query<'w, 's, (Entity, &'static ModelCopy, &'static Mesh3d, &'static GlobalTransform, &'static Aabb, Option<&'static Sways>)>,
    stays: Query<'w, 's, (), With<StaticGeometry>>,
    groups: ObjectGroups<'w, 's>,
}

impl StaticScene<'_, '_> {
    /// Every static mesh and the copies in the way of light, each mesh taken
    /// once however many show it. `own` gives the mesh an object is baked as,
    /// from the one it shows.
    pub(crate) fn take(&self, own: impl Fn(Entity, &Handle<Mesh>) -> Handle<Mesh>) -> (Vec<SurfaceInput>, Shading) {
        let mut taken: HashMap<AssetId<Mesh>, Arc<Mesh>> = default();
        let mut take = |handle: &Handle<Mesh>| -> Option<Arc<Mesh>> {
            if let Some(mesh) = taken.get(&handle.id()) {
                return Some(mesh.clone());
            }
            let mesh = Arc::new(self.meshes.get(handle)?.clone());
            taken.insert(handle.id(), mesh.clone());
            Some(mesh)
        };
        let (switched_off, parents) = (&self.switched_off, &self.parents);
        let shading = self
            .copies
            .iter()
            .filter(|(_, copy, _, at, bounds, sways)| self.stays.contains(copy.object) && casts_baked_shadow(Sways::at_rest(*sways, bounds), at))
            .filter(|(entity, ..)| casts_shadow(*entity, switched_off, parents))
            .filter_map(|(_, copy, mesh, at, ..)| Some((copy.copy(), take(&mesh.0)?, at.affine())))
            .collect();
        let surfaces = self
            .statics
            .iter()
            .filter_map(|(entity, mesh3d, transform, material)| {
                let handle = own(entity, &mesh3d.0);
                let mesh = take(&handle)?;
                let material = material.and_then(|m| self.materials.get(&m.0));
                let colors = material.map_or_else(|| vec![Vec3::ONE], |m| average_colors(m, &mesh, &self.images));
                let lit = material.is_none_or(|m| !m.unlit && m.own_light.is_none());
                let blocks = casts_shadow(entity, switched_off, parents);
                let groups = self.groups.of(entity);
                let look = look_of(material, blocks, groups);
                Some(SurfaceInput { entity, shown: handle.id(), mesh, affine: transform.affine(), blocks, groups, colors, lit, lightmap_texels: None, look })
            })
            .collect();
        (surfaces, shading)
    }

    /// What of the static object `entity`, but its place and shape, changes what
    /// a bake makes of it: its material's colour, its texture and blended
    /// textures (by their files), unlit or lit by a light of its own; whether it
    /// stops light; its Light groups. `None` if it isn't static. The same number
    /// from one run to the next.
    pub(crate) fn look_of(&self, entity: Entity) -> Option<u64> {
        let (_, _, _, material) = self.statics.get(entity).ok()?;
        let material = material.and_then(|m| self.materials.get(&m.0));
        Some(look_of(material, casts_shadow(entity, &self.switched_off, &self.parents), self.groups.of(entity)))
    }
}

/// [`StaticScene::look_of`] from what it's made of.
fn look_of(material: Option<&NosMaterial>, blocks: bool, groups: LightGroups) -> u64 {
    // A texture by its file (a handle's number differs from run to run).
    let file = |texture: Option<&Handle<Image>>| texture.and_then(|t| t.path()).map_or(0, |path| hash_of(path.to_string().bytes().map(u64::from)));
    let mut numbers = vec![u64::from(blocks), u64::from(groups.other_than_usual())];
    if let Some(m) = material {
        numbers.extend(linear_rgb(m.base_color).to_array().map(|c| u64::from(c.to_bits())));
        numbers.extend([file(m.texture.as_ref()), u64::from(m.unlit), u64::from(m.own_light.is_some())]);
        if let Some(layers) = &m.layers {
            numbers.extend(layers.textures.iter().map(|t| file(t.as_ref())).chain([file(layers.mask.as_ref()), 1]));
        }
    }
    hash_of(numbers.into_iter())
}

/// What a bake needs, taken from the level when it starts: the rest is worked
/// out in the background from this alone.
struct BakeInput {
    surfaces: Vec<SurfaceInput>,
    /// Copies in the way of light, all meshes of one after each other.
    shading: Vec<(Entity, Arc<Mesh>, Affine3A)>,
    lamps: Vec<Lamp>,
    to_sun: Vec3,
    sun: Vec3,
    sun_shadows: bool,
    ambient: Vec3,
    settings: BakeSettings,
}

impl BakeInput {
    /// Puts everything in an order that comes from the level alone, however it was
    /// loaded: which of two things in one place is hit first, and how sums of
    /// light round, follow the order. So the same level bakes the same light.
    fn put_in_order(&mut self) {
        self.surfaces.sort_by_cached_key(|s| {
            let colors: Vec<_> = s.colors.iter().map(|c| c.to_array().map(f32::to_bits)).collect();
            (bits_of(&s.affine), shape_of(&s.mesh), s.blocks, s.groups, colors)
        });
        // The meshes of one copy stay together, so first by where a copy's first is.
        let mut first: HashMap<Entity, [u32; 12]> = default();
        for (copy, _, affine) in &self.shading {
            let at = bits_of(affine);
            first.entry(*copy).and_modify(|first| *first = at.min(*first)).or_insert(at);
        }
        // A shape many copies share is read once.
        let mut shapes: HashMap<*const Mesh, u64> = default();
        self.shading.sort_by_cached_key(|(copy, mesh, affine)| {
            let shape = *shapes.entry(Arc::as_ptr(mesh)).or_insert_with(|| shape_of(mesh));
            (first[copy], *copy, bits_of(affine), shape)
        });
        self.lamps.sort_by_cached_key(|lamp| {
            let vectors = [lamp.position, lamp.axis, lamp.forward, lamp.color].map(|v| v.to_array().map(f32::to_bits));
            (vectors, [lamp.range, lamp.edge, lamp.curve, lamp.bounce].map(f32::to_bits), lamp.shadows, lamp.groups)
        });
    }

    /// Vertices worked out in all: each once for each of the two passes.
    fn vertices_to_do(&self) -> usize {
        2 * self.surfaces.iter().map(|s| s.mesh.count_vertices()).sum::<usize>()
    }
}

/// Where something is, as something to sort by.
pub(crate) fn bits_of(affine: &Affine3A) -> [u32; 12] {
    affine.to_cols_array().map(f32::to_bits)
}

/// A number for where a mesh's corners are. Not its triangles: a bake turns some.
pub(crate) fn shape_of(mesh: &Mesh) -> u64 {
    let corners = mesh.attribute(Mesh::ATTRIBUTE_POSITION).map_or(&[] as &[u8], |corners| corners.get_bytes());
    hash_of(corners.iter().map(|byte| u64::from(*byte)))
}

/// The light of an object that showed `shown` when the bake started: a colour
/// for each vertex, and the normals they were baked with.
struct BakedMesh {
    entity: Entity,
    shown: AssetId<Mesh>,
    colors: Vec<[f32; 4]>,
    normals: Vec<[f32; 3]>,
}

/// What a finished bake gives.
struct BakeOutput {
    meshes: Vec<BakedMesh>,
    occluders: StaticOccluders,
    vertices: usize,
    /// Of every vertex's light, in no order: the same light, the same number.
    fingerprint: u64,
}

/// One mesh on its way through the baker.
struct Surface<'a> {
    input: &'a SurfaceInput,
    normals: Vec<[f32; 3]>,
    /// Where rays start, and the normal there, in the world.
    vertices: Vec<(Vec3, Vec3)>,
}

/// Works out `light` at every vertex, spread over all processor cores in small
/// turns on the bakes' own threads ([`bake_pool`]), which give way to the
/// frame's: the editor keeps going while it bakes. `None` as soon as the bake
/// is dropped.
pub(crate) fn per_vertex<T: Send + 'static>(
    vertices: &[(Vec3, Vec3)],
    light: impl Fn(Vec3, Vec3) -> T + Sync,
    progress: &BakeProgress,
) -> Option<Vec<T>> {
    const TURN: usize = 64;
    let pool = bake_pool();
    let turns: Vec<&[(Vec3, Vec3)]> = vertices.chunks(TURN).collect();
    let next = AtomicUsize::new(0);
    let workers = pool.thread_num().clamp(1, turns.len().max(1));
    let (turns, next, light) = (&turns, &next, &light);
    let done: Vec<Vec<(usize, Vec<T>)>> = pool.scope(|scope| {
        for _ in 0..workers {
            scope.spawn(async move {
                let mut done = Vec::new();
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(turn) = turns.get(i).filter(|_| !progress.is_dropped()) else { return done };
                    done.push((i, turn.iter().map(|(at, normal)| light(*at, *normal)).collect::<Vec<_>>()));
                    progress.done.fetch_add(turn.len(), Ordering::Relaxed);
                }
            });
        }
    });
    if progress.is_dropped() {
        return None;
    }
    let mut done: Vec<(usize, Vec<T>)> = done.into_iter().flatten().collect();
    done.sort_unstable_by_key(|(i, _)| *i);
    Some(done.into_iter().flat_map(|(_, light)| light).collect())
}

/// The threads bakes work on (vertex light and lightmaps, [`per_vertex`]): one
/// for each processor core, each below the frame's own in Windows' order, so a
/// system the frame starts runs as soon as it's ready instead of waiting behind
/// a bake. Bakes once shared Bevy's compute threads, where its scheduler takes
/// a thread's own waiting work before the frame's: a frame now and then waited
/// 200 ms for a bake's turns in the editor (item 47). Unreal: Lightmass and
/// background work run below the game thread's priority.
pub(crate) fn bake_pool() -> &'static TaskPool {
    static POOL: std::sync::OnceLock<TaskPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        TaskPoolBuilder::new().num_threads(cores).thread_name("Light bake".into()).on_thread_spawn(behind_the_frame).build()
    })
}

/// Puts the thread it runs on below the frame's threads in Windows' order
/// (`THREAD_PRIORITY_BELOW_NORMAL`): it runs on cores the frame leaves free.
#[cfg(windows)]
fn behind_the_frame() {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThread() -> isize;
        fn SetThreadPriority(thread: isize, priority: i32) -> i32;
    }
    const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
    // SAFETY: the current thread's own handle, which needn't be closed.
    if unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) } == 0 {
        warn!("A light bake's thread couldn't be put behind the frame's: frames may wait for bakes");
    }
}

#[cfg(not(windows))]
fn behind_the_frame() {}

/// The same number for the same light: every vertex's colour, in no order.
fn fingerprint(mut colors: Vec<[u32; 4]>) -> u64 {
    colors.sort_unstable();
    hash_of(colors.iter().flatten().map(|bits| *bits as u64))
}

/// FNV-1a, the same number on every run.
pub(crate) fn hash_of(values: impl Iterator<Item = u64>) -> u64 {
    values.fold(0xcbf2_9ce4_8422_2325, |hash, value| (hash ^ value).wrapping_mul(0x0100_0000_01b3))
}

/// Works out the light of everything in `input`, on the thread it's called on
/// and the compute pool ([`per_vertex`]). `None` if the bake was dropped first.
fn bake(mut input: BakeInput, progress: &BakeProgress) -> Option<BakeOutput> {
    // Here and not as it's gathered: reading every corner would hold up the frame.
    input.put_in_order();
    let input = &input;
    let settings = &input.settings;
    let bias = settings.shadow_bias;

    // Only static geometry occludes, and only what casts shadows stops light;
    // copies that do are in its way too ([`crate::copies`]).
    let objects = input.surfaces.iter().map(|s| (&*s.mesh, s.affine, s.blocks));
    let shading = input.shading.iter().map(|(copy, mesh, affine)| (*copy, &**mesh, *affine));
    let mut occluders = StaticOccluders::with_blockers(objects, shading);
    // The same meshes in the same order.
    let surfaces: Vec<Surface> = input
        .surfaces
        .iter()
        .filter_map(|input| {
            let (normals, vertices) = surface_points(&input.mesh, &input.affine, bias)?;
            Some(Surface { input, normals, vertices })
        })
        .collect();

    let (lamps, to_sun, sun, ambient) = (&input.lamps, input.to_sun, input.sun, input.ambient);
    let ao_dirs = hemisphere_dirs(if ambient == Vec3::ZERO { 0 } else { settings.ao_samples });
    let spread = disc(settings.shadow_samples.max(1));
    let samples = spread.len() as f32;

    // Light straight from the lamps and the sun, and how much more (or less) of it
    // is given back than a real light's (each lamp's Bounce).
    let direct: Vec<Vec<(Vec3, Vec3)>> = surfaces
        .iter()
        .map(|surface| {
            // What lights it is in its Light groups; what comes back from it goes to
            // everything, whatever its groups.
            let lamps: Vec<&Lamp> = lamps.iter().filter(|lamp| lamp.groups.shares(surface.input.groups)).collect();
            per_vertex(&surface.vertices, |origin, normal| {
                // Where shadow rays start: around the vertex, but not past a
                // wall it touches.
                let (t, b) = normal.any_orthonormal_pair();
                let starts: Vec<Vec3> = spread
                    .iter()
                    .map(|p| {
                        let offset = (t * p.x + b * p.y) * settings.shadow_spread;
                        let length = offset.length();
                        if occluders.hit_within(origin, offset / length, length + bias) {
                            origin
                        } else {
                            origin + offset
                        }
                    })
                    .collect();

                let (mut light, mut more_back) = (Vec3::ZERO, Vec3::ZERO);
                let facing = normal.dot(to_sun);
                if facing > 0.0 && sun != Vec3::ZERO {
                    let blocked = if input.sun_shadows {
                        starts.iter().filter(|s| occluders.hit_within(**s, to_sun, 1.0e4)).count()
                    } else {
                        0
                    };
                    light += sun * facing * (1.0 - blocked as f32 / samples);
                }
                for lamp in &lamps {
                    if (lamp.position - origin).length() > lamp.range + lamp.axis.length() {
                        continue;
                    }
                    let (lt, lb) =
                        (lamp.position - origin).normalize_or(Vec3::Y).any_orthonormal_pair();
                    for (i, start) in starts.iter().enumerate() {
                        // Spread over the lamp, in another order than the starts
                        // so the two don't line up.
                        let j = (i * 7 + 3) % starts.len();
                        let p = spread[j] * settings.light_radius;
                        let along = (j as f32 + 0.5) / samples * 2.0 - 1.0;
                        let source = lamp.position + lamp.axis * along + lt * p.x + lb * p.y;

                        let facing = normal.dot((source - origin).normalize_or_zero());
                        if facing <= 0.0 {
                            continue;
                        }
                        let way = source - *start;
                        let length = way.length().max(1e-4);
                        if lamp.shadows && occluders.hit_within(*start, way / length, length - bias) {
                            continue;
                        }
                        let arriving = lamp.reaching(origin - source) * facing / samples;
                        light += arriving;
                        more_back += arriving * (lamp.bounce - 1.0);
                    }
                }
                (light, more_back)
            }, progress)
        })
        .collect::<Option<_>>()?;

    // Light reflected once by everything else, and what's left of the ambient.
    occluders.bounced = surfaces
        .iter()
        .zip(&direct)
        .flat_map(|(surface, light)| {
            let colors = &surface.input.colors;
            let colors = colors.iter().chain(std::iter::repeat(&colors[0]));
            light.iter().zip(colors).map(|((light, more_back), color)| (*light + *more_back).max(Vec3::ZERO) * *color)
        })
        .collect();
    let bounce_dirs = hemisphere_dirs(settings.bounce_samples);
    let mut meshes = Vec::with_capacity(surfaces.len());
    let mut every_color = Vec::new();
    for (surface, direct) in surfaces.iter().zip(&direct) {
        let indirect = per_vertex(&surface.vertices, |origin, normal| {
            let (t, b) = normal.any_orthonormal_pair();
            let turn = |d: &Vec3| t * d.x + b * d.y + normal * d.z;
            let mut light = ambient;
            if !ao_dirs.is_empty() {
                let occluded = ao_dirs
                    .iter()
                    .filter(|d| occluders.hit_within(origin, turn(d), settings.ao_distance))
                    .count();
                light *= 1.0 - settings.ao_strength * occluded as f32 / ao_dirs.len() as f32;
            }
            let reflected: Vec3 =
                bounce_dirs.iter().filter_map(|d| occluders.bounced_light(origin, turn(d))).sum();
            light + reflected * settings.bounce_strength / bounce_dirs.len().max(1) as f32
        }, progress)?;
        let colors: Vec<[f32; 4]> = direct
            .iter()
            .zip(indirect)
            .map(|((direct, _), indirect)| {
                (*direct + indirect).min(Vec3::splat(2.0)).extend(1.0).to_array()
            })
            .collect();
        every_color.extend(colors.iter().map(|c| c.map(f32::to_bits)));
        let (entity, shown, normals) = (surface.input.entity, surface.input.shown, surface.normals.clone());
        meshes.push(BakedMesh { entity, shown, colors, normals });
    }
    let vertices = surfaces.iter().map(|s| s.vertices.len()).sum();
    Some(BakeOutput { meshes, occluders, vertices, fingerprint: fingerprint(every_color) })
}

/// Writes `colors` into `mesh` as its light, turning its squares' diagonals
/// along the shadows. False if it hasn't the vertices they were baked for.
fn write_light(mesh: &mut Mesh, colors: Vec<[f32; 4]>, normals: &[[f32; 3]]) -> bool {
    if mesh.count_vertices() != colors.len() || normals.len() != colors.len() {
        return false;
    }
    let brightness: Vec<f32> = colors.iter().map(|c| c[0] + c[1] + c[2]).collect();
    turn_diagonals(mesh, &brightness, normals);
    mesh.remove_attribute(texture_layers::SECOND_COLORS);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    true
}

/// Shows a bake's light on its object, written into the mesh it shows now (so
/// what changed in it meanwhile stays), if that's still the mesh the bake
/// started from and the object is still static. An object whose mesh changed
/// meanwhile (its shape edited) is lit by the bake that change asks for.
fn put_light_on(world: &mut World, baked: BakedMesh) {
    let Ok(entity) = world.get_entity(baked.entity) else { return };
    if !entity.contains::<StaticGeometry>() {
        return; // made movable meanwhile
    }
    // Lit per pixel meanwhile, it may show its lightmap: the light goes on the mesh
    // it had, which it shows again lit per vertex.
    let lightmapped = entity.get::<Lightmapped>().cloned().filter(|l| entity.get::<Mesh3d>().is_some_and(|mesh| l.shows(&mesh.0)));
    let had = |mesh: &Mesh3d| lightmapped.as_ref().map_or_else(|| mesh.0.clone(), |l| l.original_of(&mesh.0));
    let Some(shown) = entity.get::<Mesh3d>().map(had).filter(|mesh| mesh.id() == baked.shown) else {
        return;
    };
    let (own, has_own) = (entity.contains::<LightBaked>(), entity.contains::<OwnMesh>());
    let mut meshes = world.resource_mut::<Assets<Mesh>>();
    // Baked before: the mesh is its own, lit anew where it is.
    if own {
        if let Some(mesh) = meshes.get_mut(&shown) {
            write_light(mesh, baked.colors, &baked.normals);
        }
        return;
    }
    // Meshes are often shared (instanced): each baked object gets its own copy.
    let Some(mut mesh) = meshes.get(&shown).cloned() else { return };
    if !write_light(&mut mesh, baked.colors, &baked.normals) {
        return;
    }
    let handle = meshes.add(mesh);
    let mut entity = world.entity_mut(baked.entity);
    match lightmapped {
        Some(lightmapped) => drop(entity.insert((lightmapped.having(handle), LightBaked))),
        None => drop(entity.insert((Mesh3d(handle), LightBaked))),
    }
    // As it came, kept: its painted colours make way for the light, and what's
    // chosen later (texture layers, other normals) starts from it.
    if !has_own {
        entity.insert(OwnMesh(shown));
    }
}

/// Starts a bake when one is asked for (dropping one still running), and shows
/// its light when it's done: in the background, or in this frame
/// ([`BakeSettings::in_background`]).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn bake_vertex_lighting(
    mut requests: EventReader<BakeLightingRequest>,
    scene: StaticScene,
    lights: Query<(&NosPointLight, &GlobalTransform)>,
    env: EnvironmentNow,
    settings: Res<BakeSettings>,
    mut report: ResMut<BakeReport>,
    method: Option<Res<ActiveLightingMethod>>,
    mut commands: Commands,
    mut build: ResMut<LightingBuild>,
) {
    if !requests.is_empty() {
        requests.clear();
        build.asked = true;
    }
    let mut ended = None;
    // Lit per pixel, nothing uses baked light: it waits until it does.
    if build.asked && !lighting::per_pixel(method) {
        build.asked = false;
        let (surfaces, shading) = scene.take(|_, shown| shown.clone());
        let lamps = lights
            .iter()
            .filter(|(l, _)| l.mode != LightMobility::Dynamic)
            .map(|(l, t)| Lamp::new(l, t))
            .collect();
        let input = BakeInput {
            surfaces,
            shading,
            lamps,
            to_sun: (-env.sun_direction).try_normalize().unwrap_or(Vec3::Y),
            sun: linear_rgb(env.sun_color) * env.sun_intensity,
            sun_shadows: env.sun_shadows,
            ambient: linear_rgb(env.ambient_color) * env.ambient_intensity,
            settings: settings.clone(),
        };
        // The newest edit wins: a bake still running is dropped, its light never shown.
        build.job = None;
        if settings.in_background {
            build.job = Some(BakeJob::start(input));
        } else {
            // A game: this frame waits for the light.
            let (started, progress) = (Instant::now(), BakeProgress::new(input.vertices_to_do()));
            let output = bake(input, &progress).expect("not dropped");
            ended = Some((BakeEnd::Baked(output), started));
        }
    }

    let ended = ended.or_else(|| build.job.as_ref().and_then(|job| Some((job.take_end()?, job.started))));
    let Some((end, started)) = ended else { return };
    let millis = started.elapsed().as_secs_f32() * 1000.0;
    build.job = None;
    let BakeEnd::Baked(BakeOutput { meshes: baked, occluders, vertices, fingerprint }) = end else {
        build.failures += 1;
        error!("Baking the lighting failed: the light is as it was");
        return;
    };
    let mesh_count = baked.len();
    for baked in baked {
        commands.queue(move |world: &mut World| put_light_on(world, baked));
    }
    commands.insert_resource(occluders);
    *report = BakeReport { meshes: mesh_count, vertices, millis };
    info!(
        "Baked vertex lighting: {} meshes, {} vertices in {:.1} ms",
        report.meshes, report.vertices, report.millis
    );
    debug!("Baked light's fingerprint: {fingerprint:016x}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{render::NosEnvironment, testing::until_baked};

    /// The bake on its own, in the background as in the editor, in the level
    /// `environment`.
    fn bake_app(environment: NosEnvironment) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<NosMaterial>()
            .init_asset::<Image>()
            .insert_resource(environment)
            .insert_resource(BakeSettings { in_background: true, ..default() })
            .init_resource::<BakeReport>()
            .init_resource::<LightingBuild>()
            .add_event::<BakeLightingRequest>()
            .add_systems(Update, bake_vertex_lighting);
        app
    }


    #[test]
    fn whats_attached_to_a_static_model_is_neither_its_parts_nor_static() {
        use crate::level::ObjectKind;
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<Image>()
            .init_asset::<Scene>()
            .init_asset::<NosMaterial>()
            .insert_resource(BakeCountdown(Some(0)))
            .add_event::<BakeLightingRequest>()
            .add_systems(Update, (propagate_static_flag, bake_countdown).chain());
        // A scene that's still being read.
        let scene = app.world().resource::<Assets<Scene>>().reserve_handle();
        let table = app.world_mut().spawn((LevelObject(ObjectKind::Empty), StaticGeometry, SceneRoot(scene))).id();
        let mesh = || Mesh3d(Handle::default());
        let lamp = app.world_mut().spawn((LevelObject(ObjectKind::Empty), mesh(), ChildOf(table))).id();
        let shade = app.world_mut().spawn((mesh(), ChildOf(lamp))).id();
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(app.world().resource::<BakeCountdown>().0, Some(0), "waits for the table, though a lamp is on it");
        let top = app.world_mut().spawn((mesh(), ChildOf(table))).id();
        app.update();
        app.update();
        assert_eq!(app.world().resource::<BakeCountdown>().0, None);
        let is_static = |app: &App| [top, lamp, shade].map(|e| app.world().get::<StaticGeometry>(e).is_some());
        assert_eq!(is_static(&app), [true, false, false]);
        // A Static thing on it stays so when the table no longer is, and the other way round.
        app.world_mut().entity_mut(lamp).insert(StaticGeometry);
        app.update();
        clear_static(app.world_mut(), table);
        assert_eq!(is_static(&app), [false, true, true]);
        clear_static(app.world_mut(), lamp);
        app.world_mut().entity_mut(table).insert(StaticGeometry);
        app.update();
        assert_eq!(is_static(&app), [true, false, false]);
    }

    /// The light baked into `entity`'s mesh, at its first vertex.
    fn light_of(app: &App, entity: Entity) -> Option<[f32; 4]> {
        let mesh = app.world().get::<Mesh3d>(entity)?;
        let mesh = app.world().resource::<Assets<Mesh>>().get(&mesh.0)?;
        match mesh.attribute(Mesh::ATTRIBUTE_COLOR) {
            Some(VertexAttributeValues::Float32x4(colors)) => Some(colors[0]),
            _ => None,
        }
    }

    /// A floor with enough vertices that baking it takes a while.
    fn fine_floor(app: &mut App) -> Entity {
        let mesh = Plane3d::default().mesh().size(8.0, 8.0).subdivisions(150);
        let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
        app.world_mut().spawn((StaticGeometry, Mesh3d(mesh), GlobalTransform::IDENTITY)).id()
    }

    #[test]
    fn a_bake_waits_while_the_picture_is_lit_per_pixel() {
        use crate::render::lighting::LightingMethod;
        let mut app = bake_app(default());
        app.insert_resource(ActiveLightingMethod(LightingMethod::PerPixel));
        app.world_mut().send_event(BakeLightingRequest);
        app.update();
        app.update();
        assert!(!app.world().resource::<LightingBuild>().is_running());
        assert!(!app.world().contains_resource::<StaticOccluders>(), "nothing baked per pixel");

        app.world_mut().resource_mut::<ActiveLightingMethod>().0 = LightingMethod::PerVertex;
        app.update();
        until_baked(&mut app);
        assert!(app.world().contains_resource::<StaticOccluders>(), "baked once lit per vertex again");
        app.world_mut().remove_resource::<StaticOccluders>();
        app.update();
        assert!(!app.world().resource::<LightingBuild>().is_running());
        assert!(!app.world().contains_resource::<StaticOccluders>(), "only once");
    }

    /// A Static model with components is loaded when its own scene is, not when its
    /// components are there (at once); and its model components are waited for too, so
    /// the first bake lights them.
    #[test]
    fn the_first_bake_waits_for_a_static_models_scene_and_its_model_components() {
        use crate::{level::ObjectKind, sound::SoundSource};
        let mut app = bake_app(NosEnvironment { sun_direction: Vec3::NEG_Y, ..default() });
        app.init_asset::<Scene>()
            .insert_resource(BakeCountdown(Some(0)))
            .add_systems(Update, (propagate_static_flag, bake_countdown).chain().before(bake_vertex_lighting));
        let model = |path: &str| ObjectKind::Model { path: path.into(), animated: false, autoplay: None };
        let still_loading = |app: &App| app.world().resource::<Assets<Scene>>().reserve_handle();
        let mesh = |app: &mut App| Mesh3d(app.world_mut().resource_mut::<Assets<Mesh>>().add(Plane3d::default().mesh().size(1.0, 1.0)));
        let scene = still_loading(&app);
        let fridge = app.world_mut().spawn((LevelObject(model("fridge.glb")), StaticGeometry, SceneRoot(scene), GlobalTransform::IDENTITY)).id();
        let hum = ObjectComponent { name: "Hum".into(), kind: ObjectKind::Sound(SoundSource::default()) };
        app.world_mut().spawn((hum, SoundSource::default(), ChildOf(fridge)));
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(app.world().resource::<BakeCountdown>().0, Some(0), "its own scene isn't there, though its Hum is");

        let body = mesh(&mut app);
        let body = app.world_mut().spawn((body, GlobalTransform::IDENTITY, ChildOf(fridge))).id();
        let radio = ObjectComponent { name: "Radio".into(), kind: model("radio.glb") };
        let scene = still_loading(&app);
        let radio = app.world_mut().spawn((radio, SceneRoot(scene), ChildOf(fridge))).id();
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(app.world().resource::<BakeCountdown>().0, Some(0), "its Radio's model isn't there");

        let dial = mesh(&mut app);
        let dial = app.world_mut().spawn((dial, GlobalTransform::from_xyz(0.0, 0.5, 0.0), ChildOf(radio))).id();
        app.update();
        assert_eq!(app.world().resource::<BakeCountdown>().0, None, "asked for");
        until_baked(&mut app);
        assert!(app.world().get::<StaticGeometry>(dial).is_some(), "a model component's part is its Static object's");
        assert!(light_of(&app, body).is_some() && light_of(&app, dial).is_some(), "both in the first bake");
    }

    #[test]
    fn the_light_comes_in_the_background_and_the_old_stays_until_then() {
        let mut app = bake_app(NosEnvironment { sun_direction: Vec3::NEG_Y, ..default() });
        let floor = fine_floor(&mut app);
        app.world_mut().send_event(BakeLightingRequest);
        let asked = Instant::now();
        app.update();
        let (frame, build) = (asked.elapsed(), app.world().resource::<LightingBuild>());
        assert!(build.is_running(), "baked in the background, not in the frame");
        assert!(build.progress().is_some_and(|p| p < 1.0) && build.running_for().is_some());
        assert_eq!(light_of(&app, floor), None, "no light before it's done");
        until_baked(&mut app);
        let took = Duration::from_secs_f32(app.world().resource::<BakeReport>().millis / 1000.0);
        assert!(frame < took / 2, "the frame took {frame:?}, the bake {took:?}");
        let first = light_of(&app, floor).expect("lit");
        let report = app.world().resource::<BakeReport>();
        assert_eq!((report.meshes, report.vertices), (1, 152 * 152));

        // Baked again, with the sun off: the old light until the new arrives.
        app.world_mut().resource_mut::<NosEnvironment>().sun_intensity = 0.0;
        app.world_mut().send_event(BakeLightingRequest);
        app.update();
        assert!(app.world().resource::<LightingBuild>().is_running());
        assert_eq!(light_of(&app, floor), Some(first), "kept while it bakes");
        until_baked(&mut app);
        let dark = light_of(&app, floor).unwrap();
        assert!(dark[1] < first[1] * 0.5, "{dark:?} after {first:?}");
    }

    #[test]
    fn a_newer_bake_drops_the_one_running() {
        let mut app = bake_app(NosEnvironment { sun_direction: Vec3::NEG_Y, ..default() });
        let floor = fine_floor(&mut app);
        app.world_mut().send_event(BakeLightingRequest);
        app.update();
        let older = app.world().resource::<LightingBuild>().job.as_ref().unwrap().progress.clone();
        // An edit while it bakes: the sun goes out, and a bake is asked for again.
        app.world_mut().resource_mut::<NosEnvironment>().sun_intensity = 0.0;
        app.world_mut().send_event(BakeLightingRequest);
        app.update();
        assert!(older.is_dropped(), "the older one stops");
        until_baked(&mut app);
        let sun_off = light_of(&app, floor).unwrap();

        // The same, asked once: the same light.
        let mut once = bake_app(NosEnvironment { sun_direction: Vec3::NEG_Y, sun_intensity: 0.0, ..default() });
        let other = fine_floor(&mut once);
        once.world_mut().send_event(BakeLightingRequest);
        once.update();
        until_baked(&mut once);
        assert_eq!(light_of(&once, other), Some(sun_off), "lit as the newest edit says");

        // A dropped bake's work stops by itself.
        let dropped = BakeProgress { dropped: AtomicBool::new(true), ..default() };
        assert_eq!(per_vertex(&[(Vec3::ZERO, Vec3::Y); 300], |_, _| Vec3::ONE, &dropped), None);
        let going = BakeProgress::new(300);
        assert_eq!(per_vertex(&[(Vec3::ZERO, Vec3::Y); 300], |at, _| at + Vec3::ONE, &going), Some(vec![Vec3::ONE; 300]));
        assert_eq!(going.fraction(), 1.0);
    }

    /// A bake works on threads of its own, not the ones the frame's systems run on:
    /// there a frame waited for its turns.
    #[test]
    fn bakes_work_on_their_own_threads_not_the_frames() {
        let _frames = bevy::tasks::ComputeTaskPool::get_or_init(TaskPool::default);
        let caller = std::thread::current().id();
        let progress = BakeProgress::new(4000);
        let on = per_vertex(&[(Vec3::ZERO, Vec3::Y); 4000], |_, _| (std::thread::current().id(), std::thread::current().name().map(str::to_owned)), &progress).unwrap();
        // The pool's scope lets whoever waits in it run what's queued: this test, or
        // another test's bake thread ("lighting bake") waiting at the same time. Never
        // one of Bevy's pools (named "Compute Task Pool (n)" and so on).
        let theirs = |(id, name): &(std::thread::ThreadId, Option<String>)| {
            *id == caller || name.as_deref().is_some_and(|n| n.starts_with("Light bake") || n == "lighting bake")
        };
        assert!(on.iter().all(theirs), "{:?}", on.iter().find(|t| !theirs(t)));
        let bevys = |(_, name): &(std::thread::ThreadId, Option<String>)| name.as_deref().is_some_and(|n| n.contains("Task Pool"));
        assert!(!on.iter().any(bevys), "not on Bevy's threads");
        // Whether the caller ran some of it depends on how busy the pool is; what the
        // pool itself runs is on its own threads.
        let pool_thread = bevy::tasks::block_on(bake_pool().spawn(async { std::thread::current().name().map(str::to_owned) }));
        assert!(pool_thread.as_deref().is_some_and(|n| n.starts_with("Light bake")), "the bake pool's own threads: {pool_thread:?}");
        assert!(bake_pool().thread_num() >= 1);
    }

    #[test]
    fn light_goes_only_onto_the_mesh_it_was_baked_for() {
        let mut world = World::new();
        world.init_resource::<Assets<Mesh>>();
        let mut meshes = world.resource_mut::<Assets<Mesh>>();
        let (old, new) = (meshes.add(Mesh::from(Cuboid::default())), meshes.add(Mesh::from(Cuboid::default())));
        let light = |value: f32| BakedMesh { entity: Entity::PLACEHOLDER, shown: old.id(), colors: vec![[value; 4]; 24], normals: vec![[0.0, 1.0, 0.0]; 24] };
        let same = world.spawn((StaticGeometry, Mesh3d(old.clone()))).id();
        let edited = world.spawn((StaticGeometry, Mesh3d(new.clone()))).id();
        let movable = world.spawn(Mesh3d(old.clone())).id();
        let gone = world.spawn((StaticGeometry, Mesh3d(old.clone()))).id();
        world.despawn(gone);
        for entity in [same, edited, movable, gone] {
            put_light_on(&mut world, BakedMesh { entity, ..light(1.0) });
        }
        let lit = world.get::<Mesh3d>(same).unwrap().0.clone();
        assert!(lit != old && world.entity(same).contains::<LightBaked>(), "its own copy, lit");
        assert_eq!(world.get::<OwnMesh>(same).map(|own| own.0.id()), Some(old.id()), "as it came, kept");
        assert_eq!(world.get::<Mesh3d>(edited).unwrap().0, new, "its shape changed meanwhile: the next bake lights it");
        assert!(!world.entity(edited).contains::<LightBaked>());
        assert_eq!(world.get::<Mesh3d>(movable).unwrap().0, old, "made movable meanwhile");
        let colour = |world: &World| match world.resource::<Assets<Mesh>>().get(&lit).unwrap().attribute(Mesh::ATTRIBUTE_COLOR) {
            Some(VertexAttributeValues::Float32x4(colors)) => colors[0][0],
            _ => panic!("no light"),
        };
        assert_eq!(colour(&world), 1.0);

        // Baked again: into the mesh it shows now, with what changed in it
        // while it baked (tangents made meanwhile) kept.
        world.resource_mut::<Assets<Mesh>>().get_mut(&lit).unwrap().insert_attribute(Mesh::ATTRIBUTE_TANGENT, vec![[1.0f32, 0.0, 0.0, 1.0]; 24]);
        put_light_on(&mut world, BakedMesh { entity: same, shown: lit.id(), ..light(0.5) });
        assert_eq!(world.get::<Mesh3d>(same).unwrap().0, lit, "the same mesh");
        assert_eq!(colour(&world), 0.5);
        assert!(world.resource::<Assets<Mesh>>().get(&lit).unwrap().attribute(Mesh::ATTRIBUTE_TANGENT).is_some());
        // Light for other vertices than it has: left as it is.
        put_light_on(&mut world, BakedMesh { entity: same, shown: lit.id(), colors: vec![[0.2; 4]; 3], normals: vec![[0.0, 1.0, 0.0]; 3] });
        assert_eq!(colour(&world), 0.5);

        // Showing its lightmap (lit per pixel meanwhile): onto the mesh it had,
        // which it shows again lit per vertex.
        let copy = world.resource_mut::<Assets<Mesh>>().add(Mesh::from(Cuboid::default()));
        let mapped = world.spawn((StaticGeometry, Mesh3d(copy.clone()), Lightmapped::for_test(old.clone(), copy.id()))).id();
        put_light_on(&mut world, BakedMesh { entity: mapped, ..light(1.0) });
        assert_eq!(world.get::<Mesh3d>(mapped).unwrap().0, copy, "still its lightmap's");
        let had = world.get::<Lightmapped>(mapped).unwrap().had().clone();
        assert!(had != old && had != copy && world.entity(mapped).contains::<LightBaked>());
        assert!(world.resource::<Assets<Mesh>>().get(&had).unwrap().attribute(Mesh::ATTRIBUTE_COLOR).is_some());
    }

    #[test]
    fn a_bake_dropped_as_another_level_opens_never_lands() {
        let mut app = bake_app(NosEnvironment { sun_direction: Vec3::NEG_Y, ..default() });
        let floor = fine_floor(&mut app);
        app.world_mut().send_event(BakeLightingRequest);
        app.update();
        let running = app.world().resource::<LightingBuild>().job.as_ref().unwrap().progress.clone();
        app.world_mut().resource_mut::<LightingBuild>().drop_bake();
        assert!(running.is_dropped());
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(10));
            app.update();
        }
        assert_eq!(light_of(&app, floor), None);
        assert!(!app.world().contains_resource::<StaticOccluders>());
    }

    #[test]
    fn a_game_waits_for_its_light() {
        let mut app = bake_app(NosEnvironment { sun_direction: Vec3::NEG_Y, ..default() });
        app.world_mut().resource_mut::<BakeSettings>().in_background = false;
        let floor = fine_floor(&mut app);
        app.world_mut().send_event(BakeLightingRequest);
        app.update();
        assert!(!app.world().resource::<LightingBuild>().is_running());
        assert!(light_of(&app, floor).is_some(), "lit in the frame it was asked for");
    }

    #[test]
    fn a_bake_that_fails_keeps_the_light_and_says_so() {
        let mut app = bake_app(default());
        app.world_mut().resource_mut::<LightingBuild>().job = Some(BakeJob::run("Test", 10, |_| panic!("a broken mesh")));
        let start = Instant::now();
        while app.world().resource::<LightingBuild>().is_running() {
            assert!(start.elapsed() < Duration::from_secs(10), "it never ended");
            std::thread::sleep(Duration::from_millis(1));
            app.update();
        }
        assert_eq!(app.world().resource::<LightingBuild>().failures, 1);
        assert!(!app.world().contains_resource::<StaticOccluders>());
        assert_eq!(app.world().resource::<BakeReport>().meshes, 0, "no report of a bake");
    }

    #[test]
    fn busy_while_counting_down_or_baking() {
        let mut app = bake_app(default());
        fine_floor(&mut app);
        app.init_resource::<BakeCountdown>();
        let busy = |app: &mut App| app.world_mut().run_system_cached(|status: BakeStatus| status.is_busy()).unwrap();
        assert!(!busy(&mut app));
        app.world_mut().resource_mut::<BakeCountdown>().0 = Some(2);
        assert!(busy(&mut app), "counting down");
        app.world_mut().resource_mut::<BakeCountdown>().0 = None;
        app.world_mut().send_event(BakeLightingRequest);
        app.update();
        assert!(busy(&mut app), "baking");
        until_baked(&mut app);
        assert!(!busy(&mut app));
    }

    #[test]
    fn the_sun_is_baked_with_shadows_unless_the_level_says_not() {
        let mut app = bake_app(NosEnvironment { sun_direction: Vec3::NEG_Y, ambient_intensity: 0.0, ..default() });
        let mut meshes = app.world_mut().resource_mut::<Assets<Mesh>>();
        let ground = meshes.add(Plane3d::default().mesh().size(2.0, 2.0));
        let roof = meshes.add(Cuboid::new(8.0, 0.2, 8.0));
        let floor = app.world_mut().spawn((StaticGeometry, Mesh3d(ground), GlobalTransform::IDENTITY)).id();
        app.world_mut().spawn((StaticGeometry, Mesh3d(roof), GlobalTransform::from_xyz(0.0, 3.0, 0.0)));
        let baked = |app: &mut App, shadows: bool| {
            app.world_mut().resource_mut::<NosEnvironment>().sun_shadows = shadows;
            app.world_mut().send_event(BakeLightingRequest);
            app.update();
            until_baked(app);
            let mesh = app.world().get::<Mesh3d>(floor).unwrap();
            let mesh = app.world().resource::<Assets<Mesh>>().get(&mesh.0).unwrap();
            let Some(VertexAttributeValues::Float32x4(colors)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR) else { panic!() };
            colors[0][0]
        };
        let under_roof = baked(&mut app, true);
        let through = baked(&mut app, false);
        assert!(under_roof < 0.1 && through > 0.8, "{under_roof} under the roof, {through} with no shadows");
        // With a time of day, the sun as it is then.
        let level = app.world().resource::<NosEnvironment>().clone();
        let mut at = |hours| {
            let day = crate::render::time_of_day::day_at(hours, &default(), &level);
            app.insert_resource(crate::render::time_of_day::DayNow(Some(day)));
            baked(&mut app, false)
        };
        let (noon, night) = (at(12.0), at(0.0));
        assert!(noon > 0.2 && night < noon * 0.3, "{noon} at noon, {night} at midnight");
    }

    /// A surface gets light only from lamps of its Light groups, gives back what it
    /// got to any, and shades all.
    #[test]
    fn a_bake_asks_about_light_groups() {
        let mut app = bake_app(NosEnvironment { sun_intensity: 0.0, ambient_intensity: 0.0, ..default() });
        let plane = app.world_mut().resource_mut::<Assets<Mesh>>().add(Plane3d::default().mesh().size(2.0, 2.0));
        let upside_down = GlobalTransform::from(Transform::from_xyz(0.0, 2.0, 0.0).with_rotation(Quat::from_rotation_x(std::f32::consts::PI)));
        let floor = app.world_mut().spawn((StaticGeometry, Mesh3d(plane.clone()), GlobalTransform::IDENTITY)).id();
        let below = app.world_mut().spawn((StaticGeometry, Mesh3d(plane.clone()), GlobalTransform::from_xyz(0.0, -0.5, 0.0))).id();
        let ceiling = app.world_mut().spawn((StaticGeometry, Mesh3d(plane), upside_down)).id();
        // Only down at the floor, so the ceiling has only what comes back.
        let light = NosPointLight { color: Color::WHITE, intensity: 0.5, range: 4.0, mode: LightMobility::Baked, angle: Some(80.0), ..default() };
        let down = GlobalTransform::from(Transform::from_xyz(0.0, 1.0, 0.0).looking_to(Vec3::NEG_Y, Vec3::Z));
        let lamp = app.world_mut().spawn((light, down)).id();
        let mut baked = |of_floor: LightGroups, of_lamp: LightGroups| {
            app.world_mut().entity_mut(floor).insert(of_floor);
            app.world_mut().get_mut::<NosPointLight>(lamp).unwrap().groups = of_lamp;
            app.world_mut().send_event(BakeLightingRequest);
            app.update();
            until_baked(&mut app);
            [floor, below, ceiling].map(|surface| light_of(&app, surface).unwrap()[0])
        };
        let (first, second) = (LightGroups::default(), LightGroups::new(false, true, false));
        let usual = baked(first, first);
        assert!(usual[0] > 0.02 && usual[1] == 0.0 && usual[2] > 0.002, "{usual:?}");
        assert_eq!(baked(second, first), [0.0; 3], "the floor not lit, and still in the way of what's below");
        assert_eq!(baked(second, second), usual, "back from the floor onto a ceiling in another group");
        assert_eq!(baked(LightGroups::new(true, false, true), LightGroups::new(false, true, true)), usual);
        assert_eq!(baked(first, LightGroups::new(false, false, false)), [0.0; 3], "a lamp in none");
    }

    /// A lamp shining down on the floor: the ceiling only gets what the floor
    /// gives back.
    #[test]
    fn a_lamps_bounce_and_fade_curve_are_baked() {
        let dark = NosEnvironment { sun_intensity: 0.0, ambient_intensity: 0.0, ..default() };
        let mut app = bake_app(dark);
        let plane = app.world_mut().resource_mut::<Assets<Mesh>>().add(Plane3d::default().mesh().size(2.0, 2.0));
        let upside_down = GlobalTransform::from(Transform::from_xyz(0.0, 2.0, 0.0).with_rotation(Quat::from_rotation_x(std::f32::consts::PI)));
        let floor = app.world_mut().spawn((StaticGeometry, Mesh3d(plane.clone()), GlobalTransform::IDENTITY)).id();
        let ceiling = app.world_mut().spawn((StaticGeometry, Mesh3d(plane), upside_down)).id();
        let light = NosPointLight {
            color: Color::WHITE, intensity: 0.5, range: 4.0, mode: LightMobility::Baked, angle: Some(80.0), shadows: false, ..default()
        };
        let down = GlobalTransform::from(Transform::from_xyz(0.0, 1.0, 0.0).looking_to(Vec3::NEG_Y, Vec3::Z));
        let lamp = app.world_mut().spawn((light, down)).id();
        let mut baked = |bounce: f32, fade_curve: f32| {
            let mut light = app.world_mut().get_mut::<NosPointLight>(lamp).unwrap();
            (light.bounce, light.fade_curve) = (bounce, fade_curve);
            app.world_mut().send_event(BakeLightingRequest);
            app.update();
            until_baked(&mut app);
            (light_of(&app, floor).unwrap()[0], light_of(&app, ceiling).unwrap()[0])
        };
        let (on_floor, usual) = baked(1.0, 2.0);
        assert!(on_floor > 0.02 && usual > 0.002, "{on_floor}, {usual}");
        assert_eq!(baked(0.0, 2.0), (on_floor, 0.0), "the floor as bright, nothing back");
        let (same, threefold) = baked(3.0, 2.0);
        assert!(same == on_floor && (threefold / usual - 3.0).abs() < 1e-3, "{threefold} of {usual}");
        let (slower, _) = baked(1.0, 1.0);
        let (sooner, _) = baked(1.0, 8.0);
        assert!(slower > on_floor * 1.3 && sooner < on_floor * 0.2, "{slower}, {on_floor}, {sooner}");
        assert_eq!(baked(1.0, 2.0), (on_floor, usual), "as it was");
    }

    /// Levels are loaded in any order; two floors in one place and what many lamps
    /// add up to would show it.
    #[test]
    fn the_same_level_bakes_the_same_light_whatever_order_its_loaded_in() {
        let place = |x: f32, y: f32| Transform::from_xyz(x, y, 0.3 * x);
        let down = Quat::from_rotation_x(std::f32::consts::PI);
        let things = [
            (place(0.0, 0.0), Color::srgb(1.0, 0.1, 0.1)),
            (place(0.4, 0.0), Color::srgb(0.1, 0.1, 1.0)),
            (place(0.0, 0.0), Color::srgb(0.1, 1.0, 0.1)),
            (place(0.1, 2.0).with_rotation(down), Color::WHITE),
        ];
        let lamps: Vec<_> = (0..7).map(|i| (place(i as f32 * 0.3 - 1.0, 1.0 + i as f32 * 0.07), 0.1 + i as f32 * 0.013)).collect();
        let baked = |backwards: bool| {
            let mut app = bake_app(NosEnvironment { sun_intensity: 0.0, ..default() });
            let spawn = |app: &mut App, i: usize| {
                let world = app.world_mut();
                let mesh = world.resource_mut::<Assets<Mesh>>().add(Plane3d::default().mesh().size(2.0, 2.0).subdivisions(6));
                let material = NosMaterial { base_color: things[i].1, ..default() };
                let material = world.resource_mut::<Assets<NosMaterial>>().add(material);
                let thing = (StaticGeometry, Mesh3d(mesh), MeshMaterial3d(material), GlobalTransform::from(things[i].0));
                (i, world.spawn(thing).id())
            };
            let lamp = |app: &mut App, (at, intensity): &(Transform, f32)| {
                let light = NosPointLight { intensity: *intensity, range: 5.0, mode: LightMobility::Baked, ..default() };
                app.world_mut().spawn((light, GlobalTransform::from(*at)));
            };
            let mut spawned: Vec<(usize, Entity)> = if backwards {
                lamps.iter().rev().for_each(|l| lamp(&mut app, l));
                (0..things.len()).rev().map(|i| spawn(&mut app, i)).collect()
            } else {
                lamps.iter().for_each(|l| lamp(&mut app, l));
                (0..things.len()).map(|i| spawn(&mut app, i)).collect()
            };
            spawned.sort();
            app.world_mut().send_event(BakeLightingRequest);
            app.update();
            until_baked(&mut app);
            let colors = |entity: Entity| {
                let mesh = app.world().resource::<Assets<Mesh>>().get(&app.world().get::<Mesh3d>(entity).unwrap().0).unwrap();
                let Some(VertexAttributeValues::Float32x4(colors)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR) else { panic!("not baked") };
                colors.iter().map(|c| c.map(f32::to_bits)).collect::<Vec<_>>()
            };
            let each: Vec<_> = spawned.iter().map(|(_, entity)| colors(*entity)).collect();
            (fingerprint(each.concat()), each)
        };
        let (forwards, backwards) = (baked(false), baked(true));
        assert!(forwards.1[3].iter().any(|c| c[0] != c[2]), "lit by the floors' colours");
        assert_eq!(forwards.0, backwards.0);
        assert!(forwards.1 == backwards.1);
    }

    #[test]
    fn no_light_leaks_where_walls_meet_the_ceiling() {
        // A wall whose top edge is exactly at the ceiling's underside.
        let wall = Mesh::from(Cuboid::new(4.0, 2.0, 0.2));
        let ceiling = Mesh::from(Cuboid::new(8.0, 0.2, 8.0));
        let objects = [
            (&wall, Affine3A::from_translation(Vec3::Y)),
            (&ceiling, Affine3A::from_translation(Vec3::Y * 2.1)),
        ];
        let occluders = StaticOccluders::new(objects.into_iter());
        let corners = [Vec3::new(-2.0, 2.0, 0.1), Vec3::new(2.0, 2.0, 0.1), Vec3::new(0.0, 0.0, 0.1)];
        let steps = steps_inward(&corners, [[0, 1, 2]].into_iter());
        for (corner, step) in corners.into_iter().zip(steps) {
            let origin = corner + step + Vec3::Z * 0.02;
            assert!(occluders.hit_within(origin, Vec3::Y, 10.0), "{corner}");
            assert!(!occluders.hit_within(origin, Vec3::Z, 10.0), "{corner}");
        }
        let nothing = StaticOccluders::new(std::iter::empty());
        assert!(!nothing.hit_within(Vec3::ZERO, Vec3::Y, 10.0));
    }

    #[test]
    fn what_casts_no_shadow_lets_light_through_but_is_seen() {
        let floor = Mesh::from(Plane3d::default().mesh().size(4.0, 4.0));
        let shelf = Mesh::from(Cuboid::new(1.0, 0.1, 1.0));
        let up = Affine3A::from_translation(Vec3::Y);
        let mut world = StaticOccluders::with_blockers([(&floor, Affine3A::IDENTITY, true), (&shelf, up, false)].into_iter(), std::iter::empty());
        let above_floor = Vec3::Y * 0.1;
        assert!(!world.hit_within(above_floor, Vec3::Y, 10.0), "the shelf casts no shadow");
        assert!(world.hit_within(Vec3::Y * 3.0, Vec3::NEG_Y, 10.0), "the floor does");
        world.bounced = vec![Vec3::X; 4 + 24];
        assert!(world.bounced_light(above_floor, Vec3::Y).is_some(), "the shelf is still there to bounce light");
        let none_block = StaticOccluders::with_blockers([(&shelf, up, false)].into_iter(), std::iter::empty());
        assert!(!none_block.hit_within(Vec3::ZERO, Vec3::Y, 10.0));
        let all_block = StaticOccluders::with_blockers([(&shelf, up, true)].into_iter(), std::iter::empty());
        assert!(all_block.blockers.is_none() && all_block.hit_within(Vec3::ZERO, Vec3::Y, 10.0));
    }

    #[test]
    fn squares_are_cut_along_the_shadow() {
        use bevy::{asset::RenderAssetUsages, render::mesh::PrimitiveTopology};
        let square = |light: [f32; 4]| {
            let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
                .with_inserted_indices(Indices::U32(vec![0, 1, 2, 0, 2, 3]));
            turn_diagonals(&mut mesh, &light, &[[0.0, 1.0, 0.0]; 4]);
            mesh.indices().unwrap().iter().collect::<Vec<_>>()
        };
        assert_eq!(square([0.0, 1.0, 1.0, 1.0]), [0, 1, 3, 1, 2, 3], "corner 0 in shadow");
        assert_eq!(square([1.0, 0.0, 1.0, 1.0]), [0, 1, 2, 0, 2, 3], "corner 1 in shadow");
    }

    #[test]
    fn light_bounces_off_front_sides_only() {
        let floor = Mesh::from(Plane3d::default().mesh().size(4.0, 4.0));
        let mut world = StaticOccluders::new([(&floor, Affine3A::IDENTITY)].into_iter());
        world.bounced = vec![Vec3::X; 4];
        let off = |y: f32, dir| world.bounced_light(Vec3::new(0.3, y, 0.2), dir);
        assert!(off(1.0, Vec3::NEG_Y).unwrap().abs_diff_eq(Vec3::X, 1e-5));
        assert_eq!(off(-1.0, Vec3::Y), Some(Vec3::ZERO), "from below");
        assert_eq!(off(1.0, Vec3::Y), None, "sky");
    }

    #[test]
    fn a_point_under_a_floor_or_in_a_box_is_inside() {
        let floor = Mesh::from(Plane3d::default().mesh().size(4.0, 4.0));
        let block = Mesh::from(Cuboid::new(1.0, 1.0, 1.0));
        let world = StaticOccluders::new([(&floor, Affine3A::IDENTITY), (&block, Affine3A::from_translation(Vec3::new(1.0, 0.5, 0.0)))].into_iter());
        assert!(!world.is_inside(Vec3::new(-1.0, 0.5, 0.0)), "above the floor");
        assert!(world.is_inside(Vec3::new(-1.0, -0.5, 0.0)), "under it");
        assert!(world.is_inside(Vec3::new(1.0, 0.5, 0.0)), "in the box");
        assert!(!StaticOccluders::new(std::iter::empty()).is_inside(Vec3::ZERO));
    }
}
