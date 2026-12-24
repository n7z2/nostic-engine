//! A level's navigation mesh and the ways across it: where on it a place is, the
//! shortest path between two places, a random place reachable from one. As
//! Unreal's Detour queries on its Recast mesh (`dtNavMeshQuery::findNearestPoly`,
//! `findPath` then `findStraightPath`, `findRandomPointAroundCircle`), our own: the
//! mesh is built by [`super::build`]. Seen from above every polygon is convex;
//! heights come from its triangles, which follow the floor more closely.

use std::{cmp::Ordering, collections::BinaryHeap};

use bevy::prelude::*;

/// How far round a place a query looks for the mesh when it's given no box of its
/// own: half the box's size each way, metres. Unreal: `DefaultQueryExtent` (50, 50,
/// 250 cm, its Z up).
pub const DEFAULT_EXTENT: Vec3 = Vec3::new(0.5, 2.5, 0.5);

/// How many places `random_point` tries before it gives the start itself.
const RANDOM_TRIES: usize = 16;

/// One of the mesh's polygons.
#[derive(Clone, Debug, PartialEq)]
struct NavPolygon {
    corners: Vec<Vec3>,
    /// The polygon on the other side of each side (`corners[i]` to the next), if any.
    next_to: Vec<Option<u32>>,
    /// Its surface in triangles.
    triangles: Vec<[Vec3; 3]>,
    min: Vec3,
    max: Vec3,
    middle: Vec3,
    /// Its area seen from above, square metres.
    area: f32,
    /// Which way round its corners go seen from above: 1 or -1.
    winding: f32,
}

/// A level's navigation mesh (Unreal: `ARecastNavMesh`'s data). Empty if nothing
/// in its bounds could be walked on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NavMesh {
    polygons: Vec<NavPolygon>,
}

/// One polygon as it's built: its corners (convex seen from above), the polygon
/// across each side, and its surface in triangles (none: its corners in a fan).
pub(crate) struct PolygonParts {
    pub corners: Vec<Vec3>,
    pub next_to: Vec<Option<u32>>,
    pub triangles: Vec<[Vec3; 3]>,
}

impl NavMesh {
    /// From its polygons; those with fewer than three corners are left out
    /// (and what's across a side that isn't there is nothing).
    pub(crate) fn new(parts: Vec<PolygonParts>) -> Self {
        let count = parts.len();
        let polygons = parts
            .into_iter()
            .map(|part| {
                let corners = part.corners;
                let next_to = (0..corners.len())
                    .map(|i| part.next_to.get(i).copied().flatten().filter(|n| (*n as usize) < count))
                    .collect();
                let triangles = if part.triangles.is_empty() && corners.len() >= 3 {
                    (1..corners.len() - 1).map(|i| [corners[0], corners[i], corners[i + 1]]).collect()
                } else {
                    part.triangles
                };
                let (min, max) = corners.iter().chain(triangles.iter().flatten()).fold(
                    (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
                    |(min, max), at| (min.min(*at), max.max(*at)),
                );
                let middle = corners.iter().copied().sum::<Vec3>() / corners.len().max(1) as f32;
                let signed: f32 = (1..corners.len().saturating_sub(1)).map(|i| side(corners[0], corners[i], corners[i + 1])).sum();
                let area = triangles.iter().map(|[a, b, c]| side(*a, *b, *c).abs() * 0.5).sum();
                NavPolygon { corners, next_to, triangles, min, max, middle, area, winding: if signed < 0.0 { -1.0 } else { 1.0 } }
            })
            .collect::<Vec<_>>();
        let mut mesh = Self { polygons };
        // Polygons too small to be one count as nothing, and nothing goes to them.
        let none: Vec<bool> = mesh.polygons.iter().map(|p| p.corners.len() < 3).collect();
        for polygon in &mut mesh.polygons {
            for next in &mut polygon.next_to {
                if next.is_some_and(|n| none[n as usize]) {
                    *next = None;
                }
            }
        }
        mesh
    }

    /// Whether there's nowhere on it to walk.
    pub fn is_empty(&self) -> bool {
        self.polygons.iter().all(|p| p.corners.len() < 3)
    }

    /// Its polygons as they're built: as [`Self::new`] takes them (to keep it in
    /// a file, `nav::saved`).
    pub(crate) fn parts(&self) -> Vec<PolygonParts> {
        let parts = self.polygons.iter().map(|p| PolygonParts { corners: p.corners.clone(), next_to: p.next_to.clone(), triangles: p.triangles.clone() });
        parts.collect()
    }

    /// How many polygons it has.
    pub fn polygon_count(&self) -> usize {
        self.polygons.len()
    }

    /// Each polygon's corners in order round it (those with fewer than three left
    /// out): to draw it, as the editor's Show > Navigation does. Unreal: the
    /// navigation mesh's debug geometry (`ARecastNavMesh::GetDebugGeometry`).
    pub fn outlines(&self) -> impl Iterator<Item = &[Vec3]> {
        self.polygons.iter().filter(|p| p.corners.len() >= 3).map(|p| p.corners.as_slice())
    }

    /// Tests: each polygon's corner count, what's across its sides and its area.
    #[cfg(test)]
    pub(super) fn outline(&self) -> Vec<(usize, Vec<Option<u32>>, f32)> {
        self.polygons.iter().map(|p| (p.corners.len(), p.next_to.clone(), p.area)).collect()
    }

    /// The nearest place on the mesh to `point` within `extent` of it each way
    /// (half a box's size; a size of 0 or less takes [`DEFAULT_EXTENT`]'s), and
    /// the polygon it's on. Unreal: `UNavigationSystemV1::ProjectPointToNavigation`.
    pub(crate) fn project(&self, point: Vec3, extent: Vec3) -> Option<(u32, Vec3)> {
        if !point.is_finite() {
            return None;
        }
        let extent = Vec3::select(extent.cmpgt(Vec3::ZERO), extent, DEFAULT_EXTENT);
        let mut best: Option<(f32, u32, Vec3)> = None;
        for (i, polygon) in self.polygons.iter().enumerate() {
            if polygon.corners.len() < 3
                || (point - extent).cmpgt(polygon.max).any()
                || (point + extent).cmplt(polygon.min).any()
            {
                continue;
            }
            let at = polygon.closest_to(point);
            if (at - point).abs().cmpgt(extent).any() {
                continue;
            }
            let far = at.distance_squared(point);
            if best.is_none_or(|(nearest, ..)| far < nearest) {
                best = Some((far, i as u32, at));
            }
        }
        best.map(|(_, i, at)| (i, at))
    }

    /// The shortest way from `from` to `to` across the mesh, each found within
    /// `extent` of it (as [`Self::project`]): where it starts on the mesh, each
    /// corner it turns at, and where it ends. `None` if either isn't near the
    /// mesh, or there's no way between them. Unreal:
    /// `UNavigationSystemV1::FindPathToLocationSynchronously`.
    pub(crate) fn find_path(&self, from: Vec3, to: Vec3, extent: Vec3) -> Option<Vec<Vec3>> {
        let (start, start_at) = self.project(from, extent)?;
        let (end, end_at) = self.project(to, extent)?;
        let polygons = self.polygons_between(start, start_at, end, end_at)?;
        Some(self.straighten(&polygons, start_at, end_at))
    }

    /// A random place on the mesh that can be walked to from `origin` (found within
    /// [`DEFAULT_EXTENT`]), no further from it across than `radius`. Unreal:
    /// `UNavigationSystemV1::GetRandomReachablePointInRadius`.
    pub(crate) fn random_point(&self, origin: Vec3, radius: f32, random: &mut u32) -> Option<Vec3> {
        if !radius.is_finite() {
            return None;
        }
        let (start, start_at) = self.project(origin, Vec3::ZERO)?;
        let radius = radius.max(0.0);
        // Every polygon reached through sides that come within the radius.
        let mut reached = vec![false; self.polygons.len()];
        reached[start as usize] = true;
        let mut found = vec![start];
        let mut next = 0;
        while next < found.len() {
            let polygon = &self.polygons[found[next] as usize];
            next += 1;
            for (i, across) in polygon.next_to.iter().enumerate() {
                let Some(across) = *across else { continue };
                let (a, b) = polygon.side(i);
                if reached[across as usize] || flat(closest_on_segment(start_at, a, b) - start_at).length() > radius {
                    continue;
                }
                reached[across as usize] = true;
                found.push(across);
            }
        }
        let total: f32 = found.iter().map(|p| self.polygons[*p as usize].area).sum();
        for _ in 0..RANDOM_TRIES {
            let mut pick = next_random(random) * total;
            let polygon = found
                .iter()
                .map(|p| &self.polygons[*p as usize])
                .find(|p| {
                    pick -= p.area;
                    pick <= 0.0
                })
                .unwrap_or(&self.polygons[*found.last()? as usize]);
            let at = polygon.random_point(random);
            if flat(at - start_at).length() <= radius {
                return Some(at);
            }
        }
        Some(start_at)
    }

    /// The polygons from `start` to `end` that make the shortest way between them
    /// (A* over the polygons, as Detour's, each side crossed where a line from where
    /// it was toward the end would cross it best rather than at its middle, so big
    /// polygons don't make a long way look short).
    fn polygons_between(&self, start: u32, start_at: Vec3, end: u32, end_at: Vec3) -> Option<Vec<u32>> {
        let count = self.polygons.len();
        let mut cost = vec![f32::INFINITY; count];
        let mut from = vec![u32::MAX; count];
        let mut at = vec![Vec3::ZERO; count];
        let mut done = vec![false; count];
        let mut open = BinaryHeap::new();
        cost[start as usize] = 0.0;
        at[start as usize] = start_at;
        open.push(Open { guess: start_at.distance(end_at), polygon: start });
        while let Some(Open { polygon, .. }) = open.pop() {
            if polygon == end {
                break;
            }
            if std::mem::replace(&mut done[polygon as usize], true) {
                continue;
            }
            let here = &self.polygons[polygon as usize];
            for (i, across) in here.next_to.iter().enumerate() {
                let Some(across) = *across else { continue };
                if done[across as usize] {
                    continue;
                }
                let (a, b) = here.side(i);
                let crossing = crossing_on(at[polygon as usize], end_at, a, b);
                let mut new_cost = cost[polygon as usize] + at[polygon as usize].distance(crossing);
                let mut left = crossing.distance(end_at);
                if across == end {
                    new_cost += left;
                    left = 0.0;
                }
                if new_cost < cost[across as usize] {
                    cost[across as usize] = new_cost;
                    from[across as usize] = polygon;
                    at[across as usize] = crossing;
                    open.push(Open { guess: new_cost + left, polygon: across });
                }
            }
        }
        if start != end && from[end as usize] == u32::MAX {
            return None;
        }
        let mut way = vec![end];
        while *way.last()? != start {
            way.push(from[*way.last()? as usize]);
        }
        way.reverse();
        Some(way)
    }

    /// The corners of the shortest line through those polygons' shared sides (the
    /// funnel, as Detour's `findStraightPath`), with its two ends.
    fn straighten(&self, polygons: &[u32], start: Vec3, end: Vec3) -> Vec<Vec3> {
        let mut gaps = vec![(start, start)];
        for pair in polygons.windows(2) {
            let here = &self.polygons[pair[0] as usize];
            let Some(i) = here.next_to.iter().position(|n| *n == Some(pair[1])) else { continue };
            let (a, b) = here.side(i);
            // Which end is on the left going out through it.
            let out = (a + b) * 0.5;
            gaps.push(if side(here.middle, out, a) < side(here.middle, out, b) { (a, b) } else { (b, a) });
        }
        gaps.push((end, end));

        let mut points = vec![start];
        let (mut apex, mut left, mut right) = (start, start, start);
        let (mut left_at, mut right_at) = (0, 0);
        let mut i = 1;
        while i < gaps.len() {
            let (new_left, new_right) = gaps[i];
            if side(apex, right, new_right) <= 0.0 {
                if same(apex, right) || side(apex, left, new_right) > 0.0 {
                    (right, right_at) = (new_right, i);
                } else {
                    // Past the left side: turn at its corner, and go on from there.
                    points.push(left);
                    apex = left;
                    (right, right_at) = (apex, left_at);
                    i = left_at + 1;
                    continue;
                }
            }
            if side(apex, left, new_left) >= 0.0 {
                if same(apex, left) || side(apex, right, new_left) < 0.0 {
                    (left, left_at) = (new_left, i);
                } else {
                    points.push(right);
                    apex = right;
                    (left, left_at) = (apex, right_at);
                    i = right_at + 1;
                    continue;
                }
            }
            i += 1;
        }
        points.push(end);
        points.dedup_by(|a, b| a.distance_squared(*b) < 1e-8);
        if points.len() == 1 {
            points.push(end);
        }
        points
    }
}

impl NavPolygon {
    /// Its side `i`: from corner `i` to the next.
    fn side(&self, i: usize) -> (Vec3, Vec3) {
        (self.corners[i], self.corners[(i + 1) % self.corners.len()])
    }

    /// Whether `point` is over or under it, seen from above.
    fn covers(&self, point: Vec3) -> bool {
        (0..self.corners.len()).all(|i| {
            let (a, b) = self.side(i);
            side(a, b, point) * self.winding >= -1e-5
        })
    }

    /// The place on it nearest to `point`: straight above or below it if it's
    /// over or under it, else on its nearest side.
    fn closest_to(&self, point: Vec3) -> Vec3 {
        let across = if self.covers(point) {
            point
        } else {
            (0..self.corners.len())
                .map(|i| {
                    let (a, b) = self.side(i);
                    closest_on_segment(point, a, b)
                })
                .min_by(|a, b| flat(*a - point).length_squared().total_cmp(&flat(*b - point).length_squared()))
                .unwrap_or(self.middle)
        };
        across.with_y(self.height_at(across))
    }

    /// How high it is at `point` across: on the triangle it's in, else the nearest.
    fn height_at(&self, point: Vec3) -> f32 {
        let mut nearest = (f32::INFINITY, self.middle.y);
        for [a, b, c] in &self.triangles {
            let whole = side(*a, *b, *c);
            if whole.abs() < 1e-9 {
                continue;
            }
            let (u, v, w) = (side(*b, *c, point) / whole, side(*c, *a, point) / whole, side(*a, *b, point) / whole);
            let height = u * a.y + v * b.y + w * c.y;
            let outside = (-u).max(-v).max(-w);
            if outside <= 1e-5 {
                return height;
            }
            if outside < nearest.0 {
                nearest = (outside, height);
            }
        }
        nearest.1
    }

    /// A random place on it, every part as likely.
    fn random_point(&self, random: &mut u32) -> Vec3 {
        let mut pick = next_random(random) * self.area;
        let [a, b, c] = *self
            .triangles
            .iter()
            .find(|[a, b, c]| {
                pick -= side(*a, *b, *c).abs() * 0.5;
                pick <= 0.0
            })
            .or(self.triangles.last())
            .unwrap_or(&[self.middle; 3]);
        let (s, t) = (next_random(random).sqrt(), next_random(random));
        a * (1.0 - s) + b * (s * (1.0 - t)) + c * (s * t)
    }
}

/// A polygon waiting to be looked at, cheapest guess first.
#[derive(PartialEq)]
struct Open {
    guess: f32,
    polygon: u32,
}

impl Eq for Open {}

impl Ord for Open {
    fn cmp(&self, other: &Self) -> Ordering {
        other.guess.total_cmp(&self.guess).then(other.polygon.cmp(&self.polygon))
    }
}

impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Twice the area of a, b, c seen from above, signed by which way round they go
/// (Detour's `dtTriArea2D`): above 0 when c is to the right of a to b.
fn side(a: Vec3, b: Vec3, c: Vec3) -> f32 {
    (c.x - a.x) * (b.z - a.z) - (b.x - a.x) * (c.z - a.z)
}

/// The same place seen from above.
fn same(a: Vec3, b: Vec3) -> bool {
    flat(a - b).length_squared() < 1e-8
}

/// Only across: its height left out.
fn flat(v: Vec3) -> Vec2 {
    Vec2::new(v.x, v.z)
}

/// The place on the line from a to b nearest to `point` seen from above, at the
/// line's own height there.
fn closest_on_segment(point: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let along = flat(b - a);
    let t = if along.length_squared() > 1e-12 { (flat(point - a).dot(along) / along.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
    a.lerp(b, t)
}

/// Where on the side from a to b a way from `from` to `to` is shortest, seen
/// from above: where the line between them crosses it (the line to `to` seen in
/// the side as a mirror if both are on one side of it), or its nearer end.
fn crossing_on(from: Vec3, to: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let cross = |u: Vec2, v: Vec2| u.x * v.y - u.y * v.x;
    let along = flat(b - a);
    if along.length_squared() < 1e-12 {
        return a;
    }
    let (from_side, to_side) = (cross(along, flat(from - a)), cross(along, flat(to - a)));
    let mut to = flat(to);
    if from_side * to_side > 0.0 {
        // Mirrored in the side's line.
        let at = flat(a) + along * (to - flat(a)).dot(along) / along.length_squared();
        to = at * 2.0 - to;
    }
    let way = to - flat(from);
    let turn = cross(along, way);
    let t = if turn.abs() > 1e-12 { cross(flat(from) - flat(a), way) / turn } else { 0.5 };
    a.lerp(b, if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.5 })
}

/// A number from 0 up to 1, the next from `state` (xorshift).
pub(crate) fn next_random(state: &mut u32) -> f32 {
    if *state == 0 {
        *state = 0x9E37_79B9;
    }
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    (*state >> 8) as f32 / (1u32 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square of floor from `min` to `max` across (x, z) at height `y`.
    fn square(min: Vec2, max: Vec2, y: f32) -> Vec<Vec3> {
        vec![Vec3::new(min.x, y, min.y), Vec3::new(min.x, y, max.y), Vec3::new(max.x, y, max.y), Vec3::new(max.x, y, min.y)]
    }

    fn part(corners: Vec<Vec3>, next_to: Vec<Option<u32>>) -> PolygonParts {
        PolygonParts { corners, next_to, triangles: Vec::new() }
    }

    /// A U of floor round a wall from x 1 to 2, z -3 to 0: squares 0 (x 0..1, z -3..0),
    /// 1 (x 0..3, z -4..-3) and 2 (x 2..3, z -3..0), each next to the one below.
    fn round_a_wall() -> NavMesh {
        let left = square(Vec2::new(0.0, -3.0), Vec2::new(1.0, 0.0), 0.0);
        let bottom = square(Vec2::new(0.0, -4.0), Vec2::new(3.0, -3.0), 0.0);
        let right = square(Vec2::new(2.0, -3.0), Vec2::new(3.0, 0.0), 0.0);
        // Their sides: corners (min.x, min.z) -> (min.x, max.z) -> (max.x, max.z) -> (max.x, min.z).
        // Left's side 3 (z -3, x 1 -> 0) is on the bottom; right's too; bottom's side 1
        // (z -3) is on both, so it's split: polygons only share whole sides, so the bottom
        // is given the two halves as its own corners.
        let bottom = vec![
            bottom[0],
            Vec3::new(0.0, 0.0, -3.0),
            Vec3::new(1.0, 0.0, -3.0),
            Vec3::new(2.0, 0.0, -3.0),
            Vec3::new(3.0, 0.0, -3.0),
            bottom[3],
        ];
        NavMesh::new(vec![
            part(left, vec![None, None, None, Some(1)]),
            part(bottom, vec![None, Some(0), None, Some(2), None, None]),
            part(right, vec![None, None, None, Some(1)]),
        ])
    }

    #[test]
    fn places_are_found_on_it_within_the_box_asked() {
        let mesh = round_a_wall();
        assert!(!mesh.is_empty());
        assert_eq!(mesh.polygon_count(), 3);
        let (polygon, at) = mesh.project(Vec3::new(0.5, 1.0, -1.0), Vec3::ZERO).unwrap();
        assert_eq!((polygon, at), (0, Vec3::new(0.5, 0.0, -1.0)), "straight below");
        // In the wall's gap: its nearest side.
        let (_, at) = mesh.project(Vec3::new(1.2, 0.0, -1.0), Vec3::ZERO).unwrap();
        assert!(at.abs_diff_eq(Vec3::new(1.0, 0.0, -1.0), 1e-5), "{at}");
        // The middle of the gap is 0.5 m from either side: outside a smaller box.
        assert!(mesh.project(Vec3::new(1.5, 0.0, -1.0), Vec3::new(0.4, 1.0, 0.4)).is_none());
        assert!(mesh.project(Vec3::new(0.5, 3.0, -1.0), Vec3::ZERO).is_none(), "2.5 m up and down at most");
        assert!(mesh.project(Vec3::NAN, Vec3::ZERO).is_none());
        assert!(NavMesh::default().project(Vec3::ZERO, Vec3::ZERO).is_none() && NavMesh::default().is_empty());
    }

    #[test]
    fn paths_go_round_by_the_corners() {
        let mesh = round_a_wall();
        let path = mesh.find_path(Vec3::new(0.5, 0.0, -0.5), Vec3::new(2.5, 0.0, -0.5), Vec3::ZERO).unwrap();
        let corners = [Vec3::new(0.5, 0.0, -0.5), Vec3::new(1.0, 0.0, -3.0), Vec3::new(2.0, 0.0, -3.0), Vec3::new(2.5, 0.0, -0.5)];
        assert_eq!(path.len(), corners.len(), "{path:?}");
        assert!(path.iter().zip(corners).all(|(a, b)| a.abs_diff_eq(b, 1e-4)), "{path:?}");
        // On one polygon: straight.
        assert_eq!(mesh.find_path(Vec3::new(0.2, 0.0, -0.2), Vec3::new(0.8, 0.0, -2.8), Vec3::ZERO).unwrap().len(), 2);
        // The same place: both ends, the same.
        let there = mesh.find_path(Vec3::new(0.5, 0.0, -1.0), Vec3::new(0.5, 0.0, -1.0), Vec3::ZERO).unwrap();
        assert_eq!(there, [Vec3::new(0.5, 0.0, -1.0); 2]);
        // Off it, or to a polygon nothing joins.
        assert!(mesh.find_path(Vec3::new(0.5, 0.0, -0.5), Vec3::new(9.0, 0.0, 0.0), Vec3::ZERO).is_none());
        let apart = NavMesh::new(vec![
            part(square(Vec2::ZERO, Vec2::ONE, 0.0), vec![None; 4]),
            part(square(Vec2::new(2.0, 0.0), Vec2::new(3.0, 1.0), 0.0), vec![None; 4]),
        ]);
        assert!(apart.find_path(Vec3::new(0.5, 0.0, 0.5), Vec3::new(2.5, 0.0, 0.5), Vec3::ZERO).is_none());
    }

    #[test]
    fn sides_are_crossed_where_the_way_is_shortest() {
        let (a, b) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(4.0, 1.0, 0.0));
        // Across it: where the line crosses, at the side's height there.
        let at = crossing_on(Vec3::new(1.0, 0.0, 1.0), Vec3::new(3.0, 0.0, -1.0), a, b);
        assert!(at.abs_diff_eq(Vec3::new(2.0, 0.5, 0.0), 1e-5), "{at}");
        // Past its end: the end.
        assert_eq!(crossing_on(Vec3::new(6.0, 0.0, 1.0), Vec3::new(7.0, 0.0, -1.0), a, b), b);
        // Both on one side: as if in a mirror.
        let at = crossing_on(Vec3::new(1.0, 0.0, 1.0), Vec3::new(3.0, 0.0, 1.0), a, b);
        assert!(at.abs_diff_eq(Vec3::new(2.0, 0.5, 0.0), 1e-5), "{at}");
        assert_eq!(crossing_on(Vec3::ONE, Vec3::ONE, a, a), a, "a side with no length");
    }

    #[test]
    fn heights_follow_its_triangles() {
        // A ramp: 0 high at x 0, 1 high at x 2.
        let corners = vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0), Vec3::new(2.0, 1.0, 1.0), Vec3::new(2.0, 1.0, 0.0)];
        let mesh = NavMesh::new(vec![part(corners, vec![None; 4])]);
        let (_, at) = mesh.project(Vec3::new(1.0, 2.0, 0.5), Vec3::ZERO).unwrap();
        assert!((at.y - 0.5).abs() < 1e-4, "{at}");
    }

    #[test]
    fn random_places_are_reachable_and_near() {
        let mesh = round_a_wall();
        let mut random = 7;
        let start = Vec3::new(0.5, 0.0, -0.5);
        for _ in 0..200 {
            let at = mesh.random_point(start, 1.5, &mut random).unwrap();
            assert!(flat(at - start).length() <= 1.5 + 1e-4, "{at}");
            assert!(mesh.project(at, Vec3::splat(0.01)).is_some(), "on it: {at}");
        }
        // Far enough to reach round the wall: some on the far side.
        let far: Vec<Vec3> = (0..200).map(|_| mesh.random_point(start, 10.0, &mut random).unwrap()).collect();
        assert!(far.iter().any(|at| at.x > 2.0) && far.iter().any(|at| at.x < 1.0));
        // A radius of 0: the start.
        assert_eq!(mesh.random_point(start, 0.0, &mut random), Some(start));
        assert!(mesh.random_point(Vec3::splat(50.0), 1.0, &mut random).is_none());
        assert!(mesh.random_point(start, f32::NAN, &mut random).is_none());
    }
}
