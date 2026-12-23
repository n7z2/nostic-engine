//! Simple collision shapes: what a model is solid as instead of its triangles (Unreal's
//! simple collision). Either chosen per model in its import settings
//! ([`ModelCollision`]: a hull, box, sphere or capsule round each part), or made in
//! Blender as parts of their own, named as Unreal names them: `UCX_` a convex hull,
//! `UBX_` a box, `USP_` a sphere, `UCP_` a capsule (`UCX_Chair`, `UBX_Chair_01`).
//!
//! Those parts are never drawn, baked or clicked: they're taken out of the model as soon
//! as it's placed ([`CollisionPart`]), and a model that has any is solid as them only.
//! What's solid as what is asked of [`super::SolidMeshes`].

use avian3d::prelude::Collider;
use bevy::{
    math::Affine3A,
    prelude::*,
    render::{mesh::skinning::SkinnedMesh, primitives::Aabb},
    scene::SceneInstanceReady,
};

use super::own_parts;
use crate::{import::ModelCollision, render::NosMaterial};

/// A part of a model made to be its collision, not to be seen (`UCX_` and the rest): it
/// has its mesh here instead of a `Mesh3d`, so nothing draws it. Unreal: a static mesh's
/// custom collision, imported from the parts named so.
#[derive(Component, Clone, Debug, PartialEq)]
pub(crate) struct CollisionPart {
    pub mesh: Handle<Mesh>,
    /// What it's solid as: [`ModelCollision::Hull`], `Box`, `Sphere` or `Capsule`.
    pub shape: ModelCollision,
}

/// On a model's object that has [`CollisionPart`]s: its drawn parts aren't solid.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct SolidAsParts;

/// What a part named `name` is solid as, if it's one made to be collision: Unreal's
/// prefixes, upper or lower case (`UCX_` hull, `UBX_` box, `USP_` sphere, `UCP_`
/// capsule).
pub(crate) fn collision_part_shape(name: &str) -> Option<ModelCollision> {
    match name.get(..4)?.to_ascii_uppercase().as_str() {
        "UCX_" => Some(ModelCollision::Hull),
        "UBX_" => Some(ModelCollision::Box),
        "USP_" => Some(ModelCollision::Sphere),
        "UCP_" => Some(ModelCollision::Capsule),
        _ => None,
    }
}

/// A model was placed (or built again): its collision parts are taken out of what's drawn.
pub(crate) fn on_scene_ready(trigger: Trigger<SceneInstanceReady>, mut commands: Commands) {
    let root = trigger.target();
    commands.queue(move |world: &mut World| take_collision_parts(world, root));
}

/// Makes the parts of `root` that are named as collision [`CollisionPart`]s (by their own
/// name or their node's), and marks `root` [`SolidAsParts`] if it has any. Not what's
/// attached to it, nor skinned parts (a character's body is solid as its capsule).
pub(crate) fn take_collision_parts(world: &mut World, root: Entity) {
    if world.get_entity(root).is_err() {
        return;
    }
    let mut found = false;
    for part in own_parts(world, root).into_iter().skip(1) {
        if world.get::<CollisionPart>(part).is_some() {
            found = true;
            continue;
        }
        let Some(mesh) = world.get::<Mesh3d>(part).map(|mesh| mesh.0.clone()) else { continue };
        if world.get::<SkinnedMesh>(part).is_some() {
            continue;
        }
        let named = |e: Entity| world.get::<Name>(e).and_then(|name| collision_part_shape(name.as_str()));
        let node = world.get::<ChildOf>(part).map(ChildOf::parent).filter(|node| *node != root);
        let Some(shape) = named(part).or_else(|| node.and_then(named)) else { continue };
        world
            .entity_mut(part)
            .remove::<(Mesh3d, MeshMaterial3d<StandardMaterial>, MeshMaterial3d<NosMaterial>, Aabb)>()
            .insert(CollisionPart { mesh, shape });
        found = true;
    }
    match found {
        true => world.entity_mut(root).insert(SolidAsParts),
        false => world.entity_mut(root).remove::<SolidAsParts>(),
    };
}

/// A ball or capsule round a part's corners, in the mesh's own place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RoundShape {
    Sphere { middle: Vec3, radius: f32 },
    /// From `a` to `b`, the middles of its two round ends.
    Capsule { a: Vec3, b: Vec3, radius: f32 },
}

/// The thinnest a round shape is, in metres: something flat still has one.
const THINNEST: f32 = 0.001;

impl RoundShape {
    /// The [`ModelCollision::Sphere`] or `Capsule` round these corners; `None` for
    /// another kind, or no corners.
    pub(crate) fn of(corners: &[Vec3], collision: ModelCollision) -> Option<Self> {
        let corners = || corners.iter().copied().filter(|corner| corner.is_finite());
        let (low, high) = corners().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(low, high), at| (low.min(at), high.max(at)));
        let (middle, half) = ((low + high) * 0.5, (high - low) * 0.5);
        if !middle.is_finite() {
            return None;
        }
        match collision {
            ModelCollision::Sphere => {
                let radius = corners().map(|corner| corner.distance(middle)).fold(THINNEST, f32::max);
                Some(Self::Sphere { middle, radius })
            }
            ModelCollision::Capsule => {
                // Along the longest side; as wide as the wider of the other two.
                let long = if half.x >= half.y && half.x >= half.z { 0 } else if half.y >= half.z { 1 } else { 2 };
                let radius = (0..3).filter(|axis| *axis != long).map(|axis| half[axis]).fold(THINNEST, f32::max);
                let along = Vec3::AXES[long] * (half[long] - radius).max(0.0);
                Some(Self::Capsule { a: middle - along, b: middle + along, radius })
            }
            _ => None,
        }
    }

    /// Moved and sized by `by`: its round ends as big as the most it's stretched.
    pub(crate) fn moved(self, by: &Affine3A) -> Self {
        let most = [by.matrix3.x_axis, by.matrix3.y_axis, by.matrix3.z_axis].map(|axis| axis.length()).into_iter().fold(0.0, f32::max);
        match self {
            Self::Sphere { middle, radius } => Self::Sphere { middle: by.transform_point3(middle), radius: radius * most },
            Self::Capsule { a, b, radius } => Self::Capsule { a: by.transform_point3(a), b: by.transform_point3(b), radius: radius * most },
        }
    }

    /// Its shape, and where that is from the mesh's middle (a ball's is its own middle).
    pub(crate) fn placed(self) -> (Vec3, Collider) {
        match self {
            Self::Sphere { middle, radius } => (middle, Collider::sphere(radius)),
            Self::Capsule { a, b, radius } if a.distance(b) < THINNEST => ((a + b) * 0.5, Collider::sphere(radius)),
            Self::Capsule { a, b, radius } => (Vec3::ZERO, Collider::capsule_endpoints(radius, a, b)),
        }
    }

    /// Its shape where it is in the mesh's place.
    pub(crate) fn collider(self) -> Collider {
        use avian3d::prelude::{Position, Rotation};
        match self.placed() {
            (at, shape) if at.length_squared() < 1e-12 => shape,
            (at, shape) => Collider::compound(vec![(Position(at), Rotation::default(), shape)]),
        }
    }

    /// The corners, three by three, of triangles close round it, for tools and to show it.
    pub(crate) fn triangles(self) -> Vec<Vec3> {
        use avian3d::parry::shape::{Ball, Capsule};
        let (corners, triangles) = match self {
            Self::Sphere { middle, radius } => {
                let (corners, triangles) = Ball::new(radius).to_trimesh(16, 8);
                (corners.into_iter().map(|corner| Vec3::from(corner) + middle).collect::<Vec<_>>(), triangles)
            }
            Self::Capsule { a, b, radius } => {
                let (corners, triangles) = Capsule::new(a.into(), b.into(), radius).to_trimesh(16, 4);
                (corners.into_iter().map(Vec3::from).collect(), triangles)
            }
        };
        triangles.iter().flatten().filter_map(|i| corners.get(*i as usize).copied()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use avian3d::prelude::ComputeMassProperties3d;

    #[test]
    fn parts_are_named_as_for_unreal() {
        let named = ["UCX_Chair", "ubx_Chair_01", "USP_Head", "UCP_Leg.001", "Chair", "UCX", "ÜCX_Chair", ""].map(collision_part_shape);
        let shapes = [ModelCollision::Hull, ModelCollision::Box, ModelCollision::Sphere, ModelCollision::Capsule].map(Some);
        assert_eq!(named[..4], shapes);
        assert!(named[4..].iter().all(Option::is_none));
    }

    #[test]
    fn round_shapes_fit_round_their_corners() {
        let corners: Vec<Vec3> = (0..8).map(|i| Vec3::new([0.0, 2.0][i & 1], [1.0, 1.4][(i >> 1) & 1], [0.0, 0.6][(i >> 2) & 1])).collect();
        let Some(RoundShape::Sphere { middle, radius }) = RoundShape::of(&corners, ModelCollision::Sphere) else { panic!() };
        assert!(middle.abs_diff_eq(Vec3::new(1.0, 1.2, 0.3), 1e-5) && (radius - Vec3::new(1.0, 0.2, 0.3).length()).abs() < 1e-5);
        // Along x, the longest; as wide as z, the wider of the others.
        let capsule = RoundShape::of(&corners, ModelCollision::Capsule).unwrap();
        let RoundShape::Capsule { a, b, radius } = capsule else { panic!() };
        assert!((radius - 0.3).abs() < 1e-5 && a.abs_diff_eq(Vec3::new(0.3, 1.2, 0.3), 1e-5) && b.abs_diff_eq(Vec3::new(1.7, 1.2, 0.3), 1e-5));
        // Its shape is where it is: a ray down at x = 1 meets its top.
        let hit = capsule.collider().cast_ray(Vec3::ZERO, Quat::IDENTITY, Vec3::new(1.0, 5.0, 0.3), Vec3::NEG_Y, 10.0, true);
        assert!(hit.is_some_and(|(far, _)| (far - 3.5).abs() < 1e-3), "{hit:?}");
        // Its triangles go round it, not further.
        let triangles = capsule.triangles();
        assert!(triangles.len() >= 3 * 32 && triangles.len() % 3 == 0);
        assert!(triangles.iter().all(|at| (at.y - 1.2).abs() <= 0.3 + 1e-4 && at.x >= 0.0 - 1e-4 && at.x <= 2.0 + 1e-4));
        // Moved and scaled: its ends go with it, as wide as it's stretched most.
        let RoundShape::Capsule { a, radius, .. } = capsule.moved(&Affine3A::from_scale_rotation_translation(Vec3::new(1.0, 2.0, 1.0), Quat::IDENTITY, Vec3::X)) else { panic!() };
        assert!(a.abs_diff_eq(Vec3::new(1.3, 2.4, 0.3), 1e-5) && (radius - 0.6).abs() < 1e-5);
        // Something flat or a point still has a shape; none of no corners, or of another kind.
        let flat = [Vec3::ZERO, Vec3::X];
        assert!(matches!(RoundShape::of(&flat, ModelCollision::Capsule), Some(RoundShape::Capsule { radius, .. }) if radius > 0.0));
        assert!(RoundShape::of(&[Vec3::ONE], ModelCollision::Capsule).unwrap().collider().mass(1.0) > 0.0);
        assert!(RoundShape::of(&[], ModelCollision::Sphere).is_none());
        assert!(RoundShape::of(&[Vec3::NAN], ModelCollision::Sphere).is_none());
        assert!(RoundShape::of(&corners, ModelCollision::Hull).is_none());
    }
}
