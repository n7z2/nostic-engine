//! What a way goes through: objects set as a **Navigation Link** (Properties >
//! Collision, or game code's `nav.set_navigation_link`), as a door. A move that
//! comes to one tells its class (`on_move_reached_link`), which may pause it
//! (`nav.pause`) while it opens the door and then go on (`nav.resume`); a class that
//! doesn't keeps going. Unreal: a Nav Link Proxy's smart link
//! (`ANavLinkProxy::OnSmartLinkReached`, then `ResumePathFollowing`), or a nav area
//! on a door's modifier that the path following looks at.
//!
//! Where a link is: the boxes its meshes fill (its own and its parts', turned with
//! them, not what's attached to it), as it is now: a door swung open is no longer
//! across the way. A way goes through one where a body of the walker's radius,
//! halfway up its height, moving along it would touch one of them.

use bevy::{prelude::*, render::{mesh::MeshAabb, primitives::Aabb}};

use super::{build::ProjectNavigation, mesh::NavMesh};
use crate::{level::LevelObject, project::ProjectSettings, shadows::Effect};

/// On an object: the ways characters move along tell them as they come to it (a
/// door to open, a ladder to climb), see the module's notes. Saved as the level
/// object's [`crate::level::LevelObjectData::navigation_link`]. Unreal: a smart
/// link's `bSmartLinkIsRelevant`, or a door's nav area.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct NavigationLink;

/// A move is told of a link this many metres before it would touch it, besides a
/// frame's step.
pub const LINK_AHEAD: f32 = 0.3;

/// A box a link fills in the world: its middle, and its three half sides (turned
/// and scaled).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LinkBox {
    centre: Vec3,
    half: [Vec3; 3],
}

impl LinkBox {
    /// How far along `from` → `to` (0 to 1) a body of `radius` first touches it;
    /// `None` if it doesn't.
    fn entered(&self, from: Vec3, to: Vec3, radius: f32) -> Option<f32> {
        let (mut first, mut last) = (0.0f32, 1.0f32);
        for side in self.half {
            let length = side.length();
            if length <= f32::EPSILON {
                continue; // flat that way: only the others count
            }
            let axis = side / length;
            let start = (from - self.centre).dot(axis);
            let along = (to - from).dot(axis);
            let reach = length + radius;
            if along.abs() <= f32::EPSILON {
                if start.abs() > reach {
                    return None;
                }
                continue;
            }
            let (a, b) = ((-reach - start) / along, (reach - start) / along);
            first = first.max(a.min(b));
            last = last.min(a.max(b));
            if first > last {
                return None;
            }
        }
        Some(first)
    }
}

/// Each link of the level (not `but`, nor what's on it) with the boxes it fills.
pub(crate) fn link_boxes(world: &mut World, but: Option<Entity>) -> Vec<(Entity, Vec<LinkBox>)> {
    let links: Vec<Entity> = world.query_filtered::<Entity, With<NavigationLink>>().iter(world).collect();
    let Some(meshes) = world.get_resource::<Assets<Mesh>>() else { return Vec::new() };
    let mut found = Vec::new();
    for link in links {
        if Some(link) == but || but.is_some_and(|but| is_on(world, link, but)) {
            continue;
        }
        let mut boxes = Vec::new();
        let mut parts = vec![link];
        while let Some(part) = parts.pop() {
            if world.get::<Effect>(part).is_some() {
                continue;
            }
            // Its own parts, not other objects attached to it.
            let own = |e: &Entity| world.get::<LevelObject>(*e).is_none();
            parts.extend(world.get::<Children>(part).into_iter().flat_map(|c| c.iter()).filter(own));
            let Some(mesh) = world.get::<Mesh3d>(part) else { continue };
            // The box Bevy keeps for drawing; worked out from the mesh until it has one.
            let Some(aabb) = world.get::<Aabb>(part).copied().or_else(|| meshes.get(&mesh.0).and_then(|mesh| mesh.compute_aabb())) else {
                continue;
            };
            let place = world.get::<GlobalTransform>(part).copied().unwrap_or_default().affine();
            let half = Vec3::from(aabb.half_extents);
            boxes.push(LinkBox {
                centre: place.transform_point3(aabb.center.into()),
                half: [
                    place.transform_vector3(Vec3::X * half.x),
                    place.transform_vector3(Vec3::Y * half.y),
                    place.transform_vector3(Vec3::Z * half.z),
                ],
            });
        }
        if !boxes.is_empty() {
            found.push((link, boxes));
        }
    }
    found
}

/// Whether `e` is `on` or attached to it, however far down.
fn is_on(world: &World, e: Entity, on: Entity) -> bool {
    let mut at = Some(e);
    while let Some(e) = at {
        if e == on {
            return true;
        }
        at = world.get::<ChildOf>(e).map(ChildOf::parent);
    }
    false
}

/// The links a body of `radius` and `height` going along `way` (its feet's
/// places, in order) goes through, in the order it comes to them, each with how
/// far along the way it touches it first; only as far as `within` metres along it.
pub(crate) fn links_along(boxes: &[(Entity, Vec<LinkBox>)], way: &[Vec3], radius: f32, height: f32, within: f32) -> Vec<(Entity, f32)> {
    let up = Vec3::Y * height * 0.5;
    let mut met: Vec<(Entity, f32)> = Vec::new();
    let mut gone = 0.0;
    for leg in way.windows(2) {
        if gone > within {
            break;
        }
        let (from, mut to) = (leg[0], leg[1]);
        let length = from.distance(to);
        if gone + length > within && length > 0.0 {
            to = from.lerp(to, (within - gone) / length);
        }
        let short = from.distance(to);
        for (link, link_boxes) in boxes {
            if met.iter().any(|(m, _)| m == link) {
                continue;
            }
            let first = link_boxes.iter().filter_map(|b| b.entered(from + up, to + up, radius)).reduce(f32::min);
            if let Some(t) = first {
                met.push((*link, gone + t * short));
            }
        }
        gone += length;
    }
    met.sort_by(|a, b| a.1.total_cmp(&b.1));
    met
}

/// The walker the level's mesh is built for (the project's).
pub(crate) fn walker(world: &World) -> ProjectNavigation {
    world.get_resource::<ProjectSettings>().map(|p| p.navigation.clamped()).unwrap_or_default()
}

/// The links the way from `from` to `to` goes through, in order, for the
/// project's walker: along the mesh's shortest path, or straight on a level without
/// one; none if the mesh has no way.
pub(crate) fn links_on_path(world: &mut World, mesh: Option<&NavMesh>, unbounded: bool, from: Vec3, to: Vec3) -> Vec<Entity> {
    let way = match mesh {
        Some(mesh) => mesh.find_path(from, to, Vec3::ZERO).unwrap_or_default(),
        None if unbounded => vec![from, to],
        None => Vec::new(),
    };
    if way.len() < 2 {
        return Vec::new();
    }
    let walker = walker(world);
    let boxes = link_boxes(world, None);
    links_along(&boxes, &way, walker.walker_radius, walker.walker_height, f32::INFINITY).into_iter().map(|(e, _)| e).collect()
}

/// Sets whether `of` is a link; false if it's gone.
pub(crate) fn set_navigation_link(world: &mut World, of: Entity, on: bool) -> bool {
    let Ok(mut entity) = world.get_entity_mut(of) else { return false };
    crate::level::set_marker(&mut entity, NavigationLink, on);
    true
}

/// Whether `of` is a link; false if it's gone.
pub(crate) fn is_navigation_link(world: &World, of: Entity) -> bool {
    world.get_entity(of).is_ok_and(|entity| entity.contains::<NavigationLink>())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A door 1 m wide across x, 2 m high, 0.1 thick, at z -2.
    fn door() -> LinkBox {
        LinkBox { centre: Vec3::new(0.0, 1.0, -2.0), half: [Vec3::X * 0.5, Vec3::Y, Vec3::Z * 0.05] }
    }

    #[test]
    fn a_body_touches_a_box_where_its_radius_reaches_it() {
        let door = door();
        // Straight at it from z 0 to z -4: touches 0.3 m before its near side (z -1.95).
        let t = door.entered(Vec3::new(0.0, 0.9, 0.0), Vec3::new(0.0, 0.9, -4.0), 0.3).unwrap();
        assert!((t * 4.0 - 1.65).abs() < 1e-4, "{}", t * 4.0);
        // Beside it, further than its radius: no.
        assert!(door.entered(Vec3::new(0.9, 0.9, 0.0), Vec3::new(0.9, 0.9, -4.0), 0.3).is_none());
        assert!(door.entered(Vec3::new(0.7, 0.9, 0.0), Vec3::new(0.7, 0.9, -4.0), 0.3).is_some(), "its side");
        // Short of it, or above it.
        assert!(door.entered(Vec3::new(0.0, 0.9, 0.0), Vec3::new(0.0, 0.9, -1.0), 0.3).is_none());
        assert!(door.entered(Vec3::new(0.0, 3.5, 0.0), Vec3::new(0.0, 3.5, -4.0), 0.3).is_none());
        // Already touching it: at once.
        assert_eq!(door.entered(Vec3::new(0.0, 0.9, -1.8), Vec3::new(0.0, 0.9, -4.0), 0.3), Some(0.0));
        // Turned a quarter round the y axis (swung open): along the way, not across it.
        let open = LinkBox { centre: Vec3::new(0.5, 1.0, -2.5), half: [Vec3::Z * 0.5, Vec3::Y, Vec3::X * 0.05] };
        assert!(open.entered(Vec3::new(0.0, 0.9, 0.0), Vec3::new(0.0, 0.9, -4.0), 0.3).is_none());
    }

    #[test]
    fn links_along_a_way_come_in_order_and_only_as_far_as_asked() {
        let near = (Entity::from_raw(1), vec![door()]);
        let mut far_box = door();
        far_box.centre.z = -6.0;
        let far = (Entity::from_raw(2), vec![far_box]);
        let boxes = [far, near];
        // A way with a corner: z 0 to -4, then on to -8.
        let way = [Vec3::ZERO, Vec3::new(0.0, 0.0, -4.0), Vec3::new(0.0, 0.0, -8.0)];
        let met = links_along(&boxes, &way, 0.3, 1.8, f32::INFINITY);
        assert_eq!(met.iter().map(|m| m.0.index()).collect::<Vec<_>>(), [1, 2]);
        assert!((met[0].1 - 1.65).abs() < 1e-3 && (met[1].1 - 5.65).abs() < 1e-3, "{met:?}");
        assert_eq!(links_along(&boxes, &way, 0.3, 1.8, 2.0).len(), 1, "the far one is further than 2 m");
        assert!(links_along(&boxes, &way, 0.3, 1.8, 1.5).is_empty());
        assert!(links_along(&boxes, &way[..1], 0.3, 1.8, 9.0).is_empty(), "no way");
    }
}
