//! Collision volumes: a box, sphere or capsule on an object that blocks nothing
//! and notices what comes in and goes out (Unreal's Box, Sphere and Capsule
//! Collision components set to overlap; Unity's trigger colliders).
//!
//! A volume is set in Details or from code (`physics.set_volume`) and saved with
//! the object. While playing, the engine works out every frame what is in each
//! one and tells the object's class (`on_overlap_begin` / `on_overlap_end`, in
//! `actor::overlaps`); game code asks with `physics.overlapping`. Volumes are
//! drawn as lines in the editor and in the Collision view mode. Guide:
//! `docs/manual/ActorContext.md`, "physics".

use avian3d::prelude::Collider;
use bevy::{prelude::*, render::view::RenderLayers, transform::TransformSystem};
use serde::{Deserialize, Serialize};

use crate::{
    collision::CollisionFilter,
    render::{draw_mode::DrawMode, EDITOR_LAYER},
};

pub struct VolumePlugin;

impl Plugin for VolumePlugin {
    fn build(&self, app: &mut App) {
        app.init_gizmo_group::<VolumeLines>();
        let mut store = app.world_mut().resource_mut::<GizmoConfigStore>();
        let (config, _) = store.config_mut::<VolumeLines>();
        // Only the main view, not security cameras.
        config.render_layers = RenderLayers::layer(EDITOR_LAYER);
        config.depth_bias = -0.5;
        app.add_systems(PostUpdate, draw_in_collision_mode.after(TransformSystem::TransformPropagate));
    }
}

/// The shape of a [`CollisionVolume`], in metres, before the object's scale.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Reflect)]
pub enum VolumeShape {
    /// From the middle to a side along each axis: half the size (Unreal: Box Extent).
    Box { half_size: [f32; 3] },
    Sphere { radius: f32 },
    /// Standing up along Y; `half_height` from the middle to the top, the
    /// rounded end included (Unreal: Capsule Half Height and Radius).
    Capsule { radius: f32, half_height: f32 },
}

impl Default for VolumeShape {
    fn default() -> Self {
        // Unreal's Box Collision: 32 units (0.32 m) each way; a room-sized one is
        // more use here.
        VolumeShape::Box { half_size: [1.0; 3] }
    }
}

impl VolumeShape {
    /// The names Details shows, as Unreal's components.
    pub fn name(&self) -> &'static str {
        match self {
            VolumeShape::Box { .. } => "Box",
            VolumeShape::Sphere { .. } => "Sphere",
            VolumeShape::Capsule { .. } => "Capsule",
        }
    }
}

/// A space on an object that blocks nothing and notices what is in it; one per
/// object. Turns and sizes with the object. What counts: what its collision
/// `filter` doesn't ignore and that doesn't ignore the filter's kind
/// ([`crate::collision`]: a Block counts as an overlap, as a volume blocks
/// nothing), that sets off volumes (its overlap events: Static objects, the
/// level's walls and floors, don't unless set to), never the object itself, and
/// only those with `only_tag` if it's set. Unreal: `UBoxComponent`,
/// `USphereComponent`, `UCapsuleComponent` with a collision preset and Generate
/// Overlap Events.
#[derive(Component, Clone, Debug, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(from = "SavedVolume")]
pub struct CollisionVolume {
    pub shape: VolumeShape,
    /// Where its middle is, from the object's position in its own directions
    /// (Unreal: the component's relative location).
    pub offset: [f32; 3],
    /// What sets it off: the name of a [`CollisionFilter`], built in (Overlap
    /// All Movable, Overlap Characters...) or one of the project's (Project
    /// Settings > Collision). Empty, or a name there's no filter of, is Overlap
    /// All Movable (the second said in the log). Unreal: the component's
    /// collision preset, `SetCollisionProfileName`.
    pub filter: String,
    /// Only objects with this tag (or one under it: `Item` counts `Item.Key`)
    /// count; empty for any. Unreal has none (filter in the event).
    pub only_tag: String,
}

impl Default for CollisionVolume {
    fn default() -> Self {
        Self {
            shape: VolumeShape::default(),
            offset: [0.0; 3],
            filter: CollisionFilter::OVERLAP_ALL_MOVABLE.to_owned(),
            only_tag: String::new(),
        }
    }
}

/// A [`CollisionVolume`] as levels save it, also as they did before its filter
/// was a collision filter: `triggered_by` named a trigger filter ("Anything" is
/// now Overlap All Movable, "Only Characters" Overlap Characters), and before
/// that `only_pawns: true` was Only Characters.
#[derive(Default, Deserialize)]
#[serde(default)]
struct SavedVolume {
    shape: VolumeShape,
    offset: [f32; 3],
    filter: String,
    triggered_by: String,
    only_pawns: bool,
    only_tag: String,
}

impl From<SavedVolume> for CollisionVolume {
    fn from(saved: SavedVolume) -> Self {
        let old = match saved.triggered_by.trim() {
            "" if saved.only_pawns => CollisionFilter::OVERLAP_CHARACTERS,
            "" | "Anything" => CollisionFilter::OVERLAP_ALL_MOVABLE,
            "Only Characters" => CollisionFilter::OVERLAP_CHARACTERS,
            name => name,
        };
        let filter = if saved.filter.trim().is_empty() { old.to_owned() } else { saved.filter };
        Self { shape: saved.shape, offset: saved.offset, filter, only_tag: saved.only_tag }
    }
}

impl CollisionVolume {
    /// A box, `half_size` from its middle to each side. Unreal: `SetBoxExtent`.
    pub fn cuboid(half_size: Vec3) -> Self {
        Self { shape: VolumeShape::Box { half_size: half_size.abs().to_array() }, ..default() }
    }

    /// Unreal: `SetSphereRadius`.
    pub fn sphere(radius: f32) -> Self {
        Self { shape: VolumeShape::Sphere { radius: radius.abs() }, ..default() }
    }

    /// Standing up; `half_height` from the middle to the top, its rounded end
    /// included. Unreal: `SetCapsuleSize(Radius, HalfHeight)`.
    pub fn capsule(radius: f32, half_height: f32) -> Self {
        Self { shape: VolumeShape::Capsule { radius: radius.abs(), half_height: half_height.abs() }, ..default() }
    }

    /// Its middle this far from the object's position, in the object's own
    /// directions. Unreal: `SetRelativeLocation`.
    pub fn at(mut self, offset: Vec3) -> Self {
        self.offset = offset.to_array();
        self
    }

    /// Where it is in the world on an object placed at `at`.
    pub fn placed(&self, at: &Transform) -> PlacedVolume {
        let scale = at.scale.abs();
        let across = scale.x.min(scale.z);
        let shape = match self.shape {
            VolumeShape::Box { half_size } => VolumeShape::Box { half_size: (Vec3::from(half_size).abs() * scale).to_array() },
            VolumeShape::Sphere { radius } => VolumeShape::Sphere { radius: radius.abs() * scale.min_element() },
            VolumeShape::Capsule { radius, half_height } => {
                VolumeShape::Capsule { radius: radius.abs() * across, half_height: half_height.abs() * scale.y }
            }
        };
        PlacedVolume { center: at.transform_point(Vec3::from(self.offset)), rotation: at.rotation, shape }
    }
}

/// A [`CollisionVolume`] in the world: its middle, how it's turned, and its
/// shape with the object's scale in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedVolume {
    pub center: Vec3,
    pub rotation: Quat,
    pub shape: VolumeShape,
}

impl PlacedVolume {
    /// The same shape for physics queries.
    pub(crate) fn collider(&self) -> Collider {
        let small = 0.001;
        match self.shape {
            VolumeShape::Box { half_size } => {
                let size = (Vec3::from(half_size) * 2.0).max(Vec3::splat(small));
                Collider::cuboid(size.x, size.y, size.z)
            }
            VolumeShape::Sphere { radius } => Collider::sphere(radius.max(small)),
            VolumeShape::Capsule { radius, half_height } => {
                let radius = radius.max(small);
                Collider::capsule(radius, (2.0 * (half_height - radius)).max(small))
            }
        }
    }

    /// Draws its edges.
    pub fn draw<G: GizmoConfigGroup>(&self, gizmos: &mut Gizmos<G>, color: Color) {
        let place = Isometry3d::new(self.center, self.rotation);
        match self.shape {
            VolumeShape::Box { half_size } => {
                let size = (Vec3::from(half_size) * 2.0).max(Vec3::splat(0.001));
                let box_ = Transform::from_translation(self.center).with_rotation(self.rotation).with_scale(size);
                gizmos.cuboid(box_, color);
            }
            VolumeShape::Sphere { radius } => {
                gizmos.sphere(place, radius, color);
            }
            VolumeShape::Capsule { radius, half_height } => {
                let length = (2.0 * (half_height - radius)).max(0.0);
                gizmos.primitive_3d(&Capsule3d::new(radius, length), place, color);
            }
        }
    }
}

/// The colour volumes are drawn in: Unreal's shape components' pink.
pub const VOLUME_COLOR: Color = Color::srgb(0.87, 0.58, 0.62);

/// Lines of volumes in the Collision view mode.
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct VolumeLines;

/// In the Collision view mode, every volume, also while playing.
fn draw_in_collision_mode(
    mode: Res<DrawMode>,
    mut gizmos: Gizmos<VolumeLines>,
    volumes: Query<(&CollisionVolume, &GlobalTransform)>,
) {
    if *mode != DrawMode::Collision {
        return;
    }
    for (volume, global) in &volumes {
        volume.placed(&global.compute_transform()).draw(&mut gizmos, VOLUME_COLOR);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volumes_turn_and_size_with_their_object() {
        let at = Transform::from_xyz(1.0, 2.0, 3.0)
            .with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2))
            .with_scale(Vec3::new(2.0, 3.0, -4.0));
        let boxed = CollisionVolume::cuboid(Vec3::new(0.5, 1.0, -1.5)).at(Vec3::X).placed(&at);
        assert!(boxed.center.abs_diff_eq(Vec3::new(1.0, 2.0, 1.0), 1e-5), "{boxed:?}");
        assert_eq!(boxed.shape, VolumeShape::Box { half_size: [1.0, 3.0, 6.0] });
        assert_eq!(CollisionVolume::sphere(1.0).placed(&at).shape, VolumeShape::Sphere { radius: 2.0 });
        let capsule = CollisionVolume::capsule(0.5, 1.0).placed(&at).shape;
        assert_eq!(capsule, VolumeShape::Capsule { radius: 1.0, half_height: 3.0 });

        let tagged = CollisionVolume {
            filter: CollisionFilter::OVERLAP_CHARACTERS.into(),
            only_tag: "Player".into(),
            ..CollisionVolume::sphere(1.0)
        };
        let text = ron::to_string(&tagged).unwrap();
        assert_eq!(ron::from_str::<CollisionVolume>(&text).unwrap(), tagged);
        assert_eq!(ron::from_str::<CollisionVolume>("()").unwrap(), CollisionVolume::default());
        assert_eq!(CollisionVolume::default().filter, "Overlap All Movable");
    }

    #[test]
    fn volumes_saved_before_collision_filters_still_load() {
        let read = |text: &str| ron::from_str::<CollisionVolume>(text).unwrap();
        let old = read("(only_pawns: true, only_tag: \"Player\")");
        assert_eq!((old.filter.as_str(), old.only_tag.as_str()), ("Overlap Characters", "Player"));
        assert_eq!(read("(only_pawns: false)").filter, "Overlap All Movable");
        assert_eq!(read("(triggered_by: \"Only Characters\")").filter, "Overlap Characters");
        assert_eq!(read("(triggered_by: \"Anything\")").filter, "Overlap All Movable");
        let new = read("(triggered_by: \"Pushable\", only_pawns: true)");
        assert_eq!(new.filter, "Pushable", "the filter's name comes first");
        let text = ron::to_string(&new).unwrap();
        assert!(!text.contains("only_pawns") && !text.contains("triggered_by"), "saved by the filter's name only: {text}");
        assert_eq!(read("(filter: \"Door Sweep\", triggered_by: \"Anything\")").filter, "Door Sweep");
    }
}
