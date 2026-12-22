//! Where on its lightmap each part of a model is (its lightmap UVs), and which
//! texels of it show which place in the world.
//!
//! A model from Blender can bring its own: its second UV map (glTF's
//! `TEXCOORD_1`, Bevy's `ATTRIBUTE_UV_1`), each piece apart from the others,
//! all within 0 to 1 ([`fits_a_lightmap`]: a second UV map made for something
//! else isn't used). Without one (shapes too) the engine makes them: the model's triangles in
//! pieces facing about the same way (one of six), each laid flat that way and
//! packed in rows on a square, with a texel free around each. Unreal: Generate
//! Lightmap UVs, which also packs a model's own pieces apart.
//!
//! What's made depends only on the mesh, its object's scale and how many texels a
//! metre gets, so it comes out the same each time: a lightmap saved with a level
//! fits its models when the level is opened again.

use bevy::{prelude::*, render::mesh::VertexAttributeValues};

use crate::bake::triangles_of;

/// The fewest texels across an object's lightmap.
pub const LEAST_RESOLUTION: u32 = 8;
/// The most texels across an object's lightmap: one that would need more gets
/// fewer to a metre. Two of them fit across the biggest page with their borders
/// ([`super::baker::BORDER`]).
pub const MOST_RESOLUTION: u32 = 1020;
/// Texels kept free on each side of a piece, so the texture's filtering never
/// mixes two pieces.
const MARGIN: u32 = 1;
/// How far a texel's middle may be from a triangle and still show it: one that
/// the triangle only partly covers is still read where the triangle's edge is.
const COVERS: f32 = 0.75;

/// An object's lightmap UVs: for each corner of each triangle, in the mesh's
/// order (as `Mesh::duplicate_vertices` lays them out), where it is on the
/// object's square, 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Unwrapped {
    pub corners: Vec<Vec2>,
    /// Texels across the object's square.
    pub resolution: u32,
    /// Texels to a metre the pieces were laid out with; 0 for a model's own UVs.
    pub texels_per_metre: f32,
}

impl Unwrapped {
    /// Whether these are the model's own (its second UV set), so its mesh needn't change.
    pub fn own(&self) -> bool {
        self.texels_per_metre == 0.0
    }
}

/// The mesh's corners, scaled as its object is.
fn corners_of(mesh: &Mesh, scale: Vec3) -> Option<(Vec<Vec3>, Vec<[u32; 3]>)> {
    let Some(VertexAttributeValues::Float32x3(positions)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
        return None;
    };
    let points: Vec<Vec3> = positions.iter().map(|p| Vec3::from(*p) * scale).collect();
    let triangles: Vec<[u32; 3]> = triangles_of(mesh, points.len()).filter(|t| t.iter().all(|i| (*i as usize) < points.len())).collect();
    (!triangles.is_empty()).then_some((points, triangles))
}

/// The lightmap UVs of an object showing `mesh` at `scale`: its own second UV
/// set if it has one (with as many texels as its size and `texels_per_metre`
/// give), else made with that many texels to a metre, fewer if it'd need more
/// than [`MOST_RESOLUTION`]. `None` for a mesh without triangles, or one in too
/// many pieces to fit.
pub(crate) fn unwrap(mesh: &Mesh, scale: Vec3, texels_per_metre: f32) -> Option<Unwrapped> {
    let (points, triangles) = corners_of(mesh, scale)?;
    if let Some(uvs) = own_uvs(mesh, &triangles) {
        let corners = triangles.iter().flatten().map(|i| uvs.get(*i as usize).map_or(Vec2::ZERO, |uv| Vec2::from(*uv))).collect();
        let area: f32 = triangles.iter().map(|t| area_of(t.map(|i| points[i as usize]))).sum();
        let across = (area.sqrt() * texels_per_metre.max(0.0) * 1.3).ceil() as u32;
        let resolution = round_up(across).clamp(LEAST_RESOLUTION, MOST_RESOLUTION);
        return Some(Unwrapped { corners, resolution, texels_per_metre: 0.0 });
    }
    let pieces = pieces_of(&points, &triangles);
    let mut texels_per_metre = texels_per_metre.max(0.01);
    for _ in 0..40 {
        if let Some(unwrapped) = laid_out(&points, &triangles, &pieces, texels_per_metre) {
            return Some(unwrapped);
        }
        texels_per_metre *= 0.8;
    }
    None
}

/// The same UVs again, from what [`unwrap`] gave as it was baked: the model's own,
/// or made with `texels_per_metre` (which then needn't be lowered again). `None`
/// if they don't come out as `resolution` texels across: the model changed.
pub(crate) fn unwrap_again(mesh: &Mesh, scale: Vec3, resolution: u32, texels_per_metre: f32) -> Option<Unwrapped> {
    let (points, triangles) = corners_of(mesh, scale)?;
    let own = own_uvs(mesh, &triangles).is_some();
    let unwrapped = if own != (texels_per_metre == 0.0) {
        return None;
    } else if own {
        Unwrapped { resolution, ..unwrap(mesh, scale, 0.0)? }
    } else {
        laid_out(&points, &triangles, &pieces_of(&points, &triangles), texels_per_metre)?
    };
    (unwrapped.resolution == resolution).then_some(unwrapped)
}

/// The mesh's second UV set, if it can be its lightmap's ([`fits_a_lightmap`]).
fn own_uvs<'a>(mesh: &'a Mesh, triangles: &[[u32; 3]]) -> Option<&'a Vec<[f32; 2]>> {
    match mesh.attribute(Mesh::ATTRIBUTE_UV_1) {
        Some(VertexAttributeValues::Float32x2(uvs)) if fits_a_lightmap(uvs, triangles) => Some(uvs),
        _ => None,
    }
}

/// How many texels across the overlap of a model's own lightmap UVs is looked for.
const OVERLAP_GRID: usize = 128;
/// The share of its texels a model's own lightmap UVs may have twice: about none.
const MOST_OVERLAP: f32 = 0.01;

/// Whether `uvs` can be a lightmap's: every corner within 0 to 1, and almost
/// no texel under two triangles (Unreal warns of lightmap UVs that overlap; a
/// second UV map made for something else, as a texture's again, overlaps all
/// over). Looked for on a [`OVERLAP_GRID`] square.
pub(crate) fn fits_a_lightmap(uvs: &[[f32; 2]], triangles: &[[u32; 3]]) -> bool {
    const NEAR: f32 = 1e-3;
    let corner = |i: u32| uvs.get(i as usize).map(|uv| Vec2::from(*uv));
    let mut flat = Vec::with_capacity(triangles.len());
    for triangle in triangles {
        let [Some(a), Some(b), Some(c)] = triangle.map(corner) else { return false };
        if [a, b, c].iter().any(|p| !p.is_finite() || p.min_element() < -NEAR || p.max_element() > 1.0 + NEAR) {
            return false;
        }
        flat.push([a, b, c]);
    }
    let side = OVERLAP_GRID as f32;
    let mut under = vec![0u8; OVERLAP_GRID * OVERLAP_GRID];
    for [a, b, c] in flat {
        let area = (b - a).perp_dot(c - a);
        if area.abs() < 1e-12 {
            continue;
        }
        let (low, high) = (a.min(b).min(c) * side, a.max(b).max(c) * side);
        let (x0, y0) = (low.x.floor().max(0.0) as usize, low.y.floor().max(0.0) as usize);
        let (x1, y1) = ((high.x.ceil() as usize).min(OVERLAP_GRID), (high.y.ceil() as usize).min(OVERLAP_GRID));
        for y in y0..y1 {
            for x in x0..x1 {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) / side;
                // Strictly inside: a texel on an edge two triangles share isn't overlap.
                let w = [(c - b).perp_dot(p - b), (a - c).perp_dot(p - c), (b - a).perp_dot(p - a)].map(|w| w / area);
                if w.iter().all(|w| *w > 1e-4) {
                    under[y * OVERLAP_GRID + x] = under[y * OVERLAP_GRID + x].saturating_add(1);
                }
            }
        }
    }
    let used = under.iter().filter(|n| **n > 0).count();
    let twice = under.iter().filter(|n| **n > 1).count();
    used > 0 && twice as f32 <= used as f32 * MOST_OVERLAP
}

fn round_up(texels: u32) -> u32 {
    texels.div_ceil(4) * 4
}

fn area_of([a, b, c]: [Vec3; 3]) -> f32 {
    (b - a).cross(c - a).length() / 2.0
}

/// Which of the six ways (+X, -X, +Y...) a triangle faces most.
fn facing([a, b, c]: [Vec3; 3]) -> usize {
    let normal = (b - a).cross(c - a);
    let along = normal.abs();
    let axis = if along.x >= along.y && along.x >= along.z { 0 } else if along.y >= along.z { 1 } else { 2 };
    axis * 2 + usize::from(normal[axis] < 0.0)
}

/// A point laid flat the way `way` faces.
fn flat(point: Vec3, way: usize) -> Vec2 {
    match way / 2 {
        0 => Vec2::new(point.z, point.y),
        1 => Vec2::new(point.x, point.z),
        _ => Vec2::new(point.x, point.y),
    }
}

/// A piece: triangles that touch and face the same way.
struct Piece {
    way: usize,
    triangles: Vec<usize>,
    /// Its corner nearest the start, laid flat, and how big it is, in metres.
    min: Vec2,
    size: Vec2,
    /// Its first vertex: two pieces alike in all else are told apart by it.
    first: u32,
}

/// The mesh in pieces. What's in a piece depends only on which vertices its
/// triangles share and which way they face: not on how a square is cut in two.
fn pieces_of(points: &[Vec3], triangles: &[[u32; 3]]) -> Vec<Piece> {
    let ways: Vec<usize> = triangles.iter().map(|t| facing(t.map(|i| points[i as usize]))).collect();
    let mut parent: Vec<usize> = (0..triangles.len()).collect();
    fn root(parent: &mut [usize], mut at: usize) -> usize {
        while parent[at] != at {
            parent[at] = parent[parent[at]];
            at = parent[at];
        }
        at
    }
    // The first triangle of each way at each vertex: the others there join it.
    let mut first_at = vec![[usize::MAX; 6]; points.len()];
    for (t, triangle) in triangles.iter().enumerate() {
        for vertex in triangle {
            let first = &mut first_at[*vertex as usize][ways[t]];
            if *first == usize::MAX {
                *first = t;
            } else {
                let (a, b) = (root(&mut parent, *first), root(&mut parent, t));
                parent[a.max(b)] = a.min(b);
            }
        }
    }
    let mut pieces: Vec<Piece> = Vec::new();
    let mut piece_of = vec![usize::MAX; triangles.len()];
    for t in 0..triangles.len() {
        let r = root(&mut parent, t);
        if piece_of[r] == usize::MAX {
            piece_of[r] = pieces.len();
            pieces.push(Piece { way: ways[t], triangles: Vec::new(), min: Vec2::ZERO, size: Vec2::ZERO, first: u32::MAX });
        }
        pieces[piece_of[r]].triangles.push(t);
    }
    for piece in &mut pieces {
        let (mut min, mut max) = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
        for t in &piece.triangles {
            for vertex in triangles[*t] {
                let at = flat(points[vertex as usize], piece.way);
                (min, max) = (min.min(at), max.max(at));
                piece.first = piece.first.min(vertex);
            }
        }
        (piece.min, piece.size) = (min, (max - min).max(Vec2::ZERO));
    }
    pieces
}

/// The pieces packed on the smallest square they fit with `texels_per_metre`, in
/// rows, the tallest first; `None` if that's more than [`MOST_RESOLUTION`] across.
fn laid_out(points: &[Vec3], triangles: &[[u32; 3]], pieces: &[Piece], texels_per_metre: f32) -> Option<Unwrapped> {
    // Each piece's texels: as many as it spans, one more as it needn't start on
    // a texel's edge, and the margin around.
    let cells: Vec<UVec2> = pieces
        .iter()
        .map(|piece| (piece.size * texels_per_metre).ceil().as_uvec2() + UVec2::splat(1 + 2 * MARGIN))
        .collect();
    let mut order: Vec<usize> = (0..pieces.len()).collect();
    order.sort_by_key(|i| {
        let piece = &pieces[*i];
        (std::cmp::Reverse(cells[*i].y), std::cmp::Reverse(cells[*i].x), piece.way, piece.min.to_array().map(f32::to_bits), piece.first)
    });
    let area: u64 = cells.iter().map(|c| u64::from(c.x) * u64::from(c.y)).sum();
    let widest = cells.iter().map(|c| c.x.max(c.y)).max().unwrap_or(1);
    let mut side = round_up(((area as f64).sqrt().ceil() as u32).max(widest)).max(LEAST_RESOLUTION);
    let places = loop {
        if side > MOST_RESOLUTION {
            return None;
        }
        if let Some(places) = in_rows(order.iter().map(|i| cells[*i]), side) {
            break places;
        }
        side = round_up(side + side / 12 + 1);
    };
    let mut corners = vec![Vec2::ZERO; triangles.len() * 3];
    for (place, i) in places.into_iter().zip(&order) {
        let piece = &pieces[*i];
        let start = (place + UVec2::splat(MARGIN)).as_vec2() + 0.5;
        for t in &piece.triangles {
            for (k, vertex) in triangles[*t].iter().enumerate() {
                let at = (flat(points[*vertex as usize], piece.way) - piece.min) * texels_per_metre;
                corners[t * 3 + k] = (start + at) / side as f32;
            }
        }
    }
    Some(Unwrapped { corners, resolution: side, texels_per_metre })
}

/// Boxes of `sizes` in rows on a square `side` across, each where it starts;
/// `None` if they don't fit.
pub(crate) fn in_rows(sizes: impl Iterator<Item = UVec2>, side: u32) -> Option<Vec<UVec2>> {
    let (mut at, mut row) = (UVec2::ZERO, 0);
    let mut places = Vec::new();
    for size in sizes {
        if size.x > side {
            return None;
        }
        if at.x + size.x > side {
            at = UVec2::new(0, at.y + row);
            row = 0;
        }
        places.push(at);
        at.x += size.x;
        row = row.max(size.y);
    }
    (at.y + row <= side).then_some(places)
}

/// A texel of an object's lightmap and the place in the world it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Texel {
    pub at: Vec3,
    pub normal: Vec3,
}

/// Which place each texel of an object's square shows (`None`: no triangle's),
/// row by row: the middle of each texel on its triangle, or the nearest point of
/// it for one the triangle only partly covers, a little way into it. Where two
/// triangles cover one, the nearer shows; the first if both do.
pub(crate) fn texels_of(mesh: &Mesh, unwrapped: &Unwrapped, affine: &bevy::math::Affine3A) -> Vec<Option<Texel>> {
    let side = unwrapped.resolution as usize;
    let mut found: Vec<Option<(f32, usize, Vec3)>> = vec![None; side * side];
    let Some(VertexAttributeValues::Float32x3(positions)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
        return vec![None; side * side];
    };
    let normals = match mesh.attribute(Mesh::ATTRIBUTE_NORMAL) {
        Some(VertexAttributeValues::Float32x3(normals)) if normals.len() == positions.len() => Some(normals),
        _ => None,
    };
    let triangles: Vec<[u32; 3]> = triangles_of(mesh, positions.len()).filter(|t| t.iter().all(|i| (*i as usize) < positions.len())).collect();
    // Normals turn as the surface does when it's stretched more one way.
    let turn_normal = affine.matrix3.inverse().transpose();
    for t in 0..triangles.len() {
        let Some(uv) = unwrapped.corners.get(t * 3..t * 3 + 3) else { break };
        let corners = [uv[0], uv[1], uv[2]].map(|uv| uv * side as f32);
        let (low, high) = (corners[0].min(corners[1]).min(corners[2]), corners[0].max(corners[1]).max(corners[2]));
        let (first, last) = ((low - 1.0).floor().max(Vec2::ZERO), (high + 1.0).ceil().min(Vec2::splat(side as f32)));
        for y in first.y as usize..last.y as usize {
            for x in first.x as usize..last.x as usize {
                let middle = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let Some((weights, distance)) = nearest_on(corners, middle) else { continue };
                let slot = &mut found[y * side + x];
                if distance <= COVERS && slot.is_none_or(|(best, ..)| distance < best) {
                    *slot = Some((distance, t, weights));
                }
            }
        }
    }
    found
        .into_iter()
        .map(|slot| {
            let (_, t, weights) = slot?;
            let triangle = triangles[t];
            let local = |i: usize| Vec3::from(positions[triangle[i] as usize]);
            let corners = [0, 1, 2].map(|i| affine.transform_point3(local(i)));
            let at = corners[0] * weights.x + corners[1] * weights.y + corners[2] * weights.z;
            let face = (corners[1] - corners[0]).cross(corners[2] - corners[0]).normalize_or(Vec3::Y);
            let normal = match normals {
                Some(normals) => {
                    let n = |i: usize| Vec3::from(normals[triangle[i] as usize]);
                    turn_normal.mul_vec3(n(0) * weights.x + n(1) * weights.y + n(2) * weights.z).normalize_or(face)
                }
                None => face,
            };
            // A little way in from its edges: where a wall meets the ceiling, its
            // edge is in the ceiling too.
            let middle = (corners[0] + corners[1] + corners[2]) / 3.0;
            Some(Texel { at: at + (middle - at).clamp_length_max(0.02), normal })
        })
        .collect()
}

/// How much of each corner of the triangle `corners` the point of it nearest to
/// `point` is (all of them 0 to 1, summing to 1), and how far that is from
/// `point`. `None` for a triangle with no area.
fn nearest_on([a, b, c]: [Vec2; 3], point: Vec2) -> Option<(Vec3, f32)> {
    let twice_area = (b - a).perp_dot(c - a);
    if twice_area.abs() < 1e-12 {
        return None;
    }
    let weights = Vec3::new((b - point).perp_dot(c - point), (c - point).perp_dot(a - point), (a - point).perp_dot(b - point)) / twice_area;
    if weights.min_element() >= 0.0 {
        return Some((weights, 0.0));
    }
    // Outside: the nearest point of its three edges.
    let on_edge = |from: Vec2, to: Vec2| {
        let along = ((point - from).dot(to - from) / (to - from).length_squared().max(1e-20)).clamp(0.0, 1.0);
        (along, from.lerp(to, along).distance(point))
    };
    let edges = [(on_edge(a, b), 0), (on_edge(b, c), 1), (on_edge(c, a), 2)];
    let ((along, distance), edge) = edges.into_iter().min_by(|x, y| x.0 .1.total_cmp(&y.0 .1)).expect("three");
    let weights = match edge {
        0 => Vec3::new(1.0 - along, along, 0.0),
        1 => Vec3::new(0.0, 1.0 - along, along),
        _ => Vec3::new(along, 0.0, 1.0 - along),
    };
    Some((weights, distance))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use bevy::{math::Affine3A, render::mesh::Indices};

    fn boxed(size: Vec3) -> Mesh {
        Cuboid::from_size(size).mesh().build()
    }

    /// Whether two triangles on the square overlap: some texel middle inside both.
    fn overlap(a: [Vec2; 3], b: [Vec2; 3], side: f32) -> bool {
        let inside = |t: [Vec2; 3], p: Vec2| nearest_on(t.map(|c| c * side), p).is_some_and(|(w, d)| d == 0.0 && w.min_element() > 1e-4);
        (0..side as u32).any(|y| (0..side as u32).any(|x| {
            let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            inside(a, p) && inside(b, p)
        }))
    }

    #[test]
    fn a_box_is_laid_out_in_six_pieces_apart_on_its_square() {
        let mesh = boxed(Vec3::new(2.0, 1.0, 0.5));
        let made = unwrap(&mesh, Vec3::ONE, 16.0).unwrap();
        assert!(!made.own() && made.texels_per_metre == 16.0);
        assert_eq!(made.corners.len(), 36, "each corner of its 12 triangles");
        assert!(made.corners.iter().all(|uv| uv.x > 0.0 && uv.y > 0.0 && uv.x < 1.0 && uv.y < 1.0), "within its square");
        let points: Vec<Vec3> = match mesh.attribute(Mesh::ATTRIBUTE_POSITION) {
            Some(VertexAttributeValues::Float32x3(p)) => p.iter().map(|p| Vec3::from(*p)).collect(),
            _ => unreachable!(),
        };
        let triangles: Vec<[u32; 3]> = triangles_of(&mesh, points.len()).collect();
        assert_eq!(pieces_of(&points, &triangles).len(), 6);
        let side = made.resolution as f32;
        // Its sides face along the axes, so laid flat they're as big: 16 texels to a metre.
        for (t, triangle) in triangles.iter().enumerate() {
            for (i, j) in [(0, 1), (1, 2), (2, 0)] {
                let on_square = (made.corners[t * 3 + i] - made.corners[t * 3 + j]).length() * side;
                let in_world = points[triangle[i] as usize].distance(points[triangle[j] as usize]) * 16.0;
                assert!((on_square - in_world).abs() < 1e-3, "{on_square} against {in_world}");
            }
        }
        let tri = |t: usize| [made.corners[t * 3], made.corners[t * 3 + 1], made.corners[t * 3 + 2]];
        for a in 0..12 {
            for b in a + 1..12 {
                assert!(!overlap(tri(a), tri(b), side), "triangles {a} and {b} overlap");
            }
        }
    }

    #[test]
    fn the_same_mesh_is_laid_out_the_same_however_its_squares_are_cut() {
        let mut floor = Plane3d::default().mesh().size(4.0, 4.0).subdivisions(3).build();
        let made = unwrap(&floor, Vec3::ONE, 10.0).unwrap();
        assert_eq!(unwrap_again(&floor, Vec3::ONE, made.resolution, made.texels_per_metre), Some(made.clone()));
        assert_eq!(unwrap_again(&floor, Vec3::ONE, made.resolution + 4, made.texels_per_metre), None, "not what was baked");
        // Each square cut along its other diagonal, as the vertex bake may: every
        // corner of the same vertex lands where it did.
        let where_of = |mesh: &Mesh, made: &Unwrapped| {
            let mut at: Vec<(u32, [u32; 2])> = triangles_of(mesh, 16).flatten().zip(&made.corners).map(|(v, uv)| (v, uv.to_array().map(f32::to_bits))).collect();
            at.sort();
            at.dedup();
            at
        };
        let before = where_of(&floor, &made);
        let Some(Indices::U32(indices)) = floor.indices_mut() else { unreachable!() };
        for square in indices.chunks_exact_mut(6) {
            // Each half starting with its corner the other hasn't: (u1, a, b) and (u2, b, a).
            let (first, second) = ([square[0], square[1], square[2]], [square[3], square[4], square[5]]);
            let own = |t: [u32; 3], other: [u32; 3]| (0..3).find(|i| !other.contains(&t[*i])).unwrap();
            let (i, j) = (own(first, second), own(second, first));
            let [u1, a, b] = [first[i], first[(i + 1) % 3], first[(i + 2) % 3]];
            let u2 = second[j];
            square.copy_from_slice(&[u1, a, u2, u1, u2, b]);
        }
        assert_ne!(triangles_of(&floor, 25).collect::<Vec<_>>(), triangles_of(&Plane3d::default().mesh().size(4.0, 4.0).subdivisions(3).build(), 25).collect::<Vec<_>>());
        let turned = unwrap(&floor, Vec3::ONE, 10.0).unwrap();
        assert_eq!(turned.resolution, made.resolution);
        assert_eq!(where_of(&floor, &turned), before);
    }

    /// Lightmap UVs for each of `mesh`'s vertices, as from Blender: the engine's.
    pub(crate) fn good_own_uvs(mesh: &Mesh) -> Vec<[f32; 2]> {
        let made = unwrap(mesh, Vec3::ONE, 16.0).unwrap();
        let mut own = vec![[0.0; 2]; mesh.count_vertices()];
        for (corner, i) in triangles_of(mesh, own.len()).flatten().enumerate() {
            own[i as usize] = made.corners[corner].to_array();
        }
        own
    }

    #[test]
    fn a_models_own_second_uv_set_is_used_as_it_is() {
        let mut mesh = boxed(Vec3::ONE);
        let count = mesh.count_vertices();
        let own = good_own_uvs(&mesh);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, own.clone());
        let made = unwrap(&mesh, Vec3::splat(2.0), 16.0).unwrap();
        assert!(made.own());
        let first: Vec<u32> = triangles_of(&mesh, count).flatten().take(3).collect();
        assert_eq!(&made.corners[..3], &first.iter().map(|i| Vec2::from(own[*i as usize])).collect::<Vec<_>>()[..]);
        // 24 m² at 16 a metre: about 4.9 × 16 × 1.3 = 102 across.
        assert_eq!(made.resolution, 104);
        assert_eq!(unwrap_again(&mesh, Vec3::splat(2.0), 104, 0.0), Some(made));
        assert_eq!(unwrap_again(&mesh, Vec3::splat(2.0), 104, 16.0), None, "made UVs aren't the model's own");
    }

    #[test]
    fn a_second_uv_set_made_for_something_else_isnt_a_lightmaps() {
        let mut mesh = boxed(Vec3::ONE);
        let triangles: Vec<[u32; 3]> = triangles_of(&mesh, 24).collect();
        let good = good_own_uvs(&mesh);
        assert!(fits_a_lightmap(&good, &triangles));
        // Each face on the whole square, as a texture's: all over each other.
        let again: Vec<[f32; 2]> = (0..24).map(|i| [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]][i % 4]).collect();
        let outside: Vec<[f32; 2]> = good.iter().map(|[u, v]| [u * 2.0 - 0.5, *v]).collect();
        for wrong in [again, outside, good[..20].to_vec()] {
            assert!(!fits_a_lightmap(&wrong, &triangles));
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, wrong);
            let made = unwrap(&mesh, Vec3::ONE, 16.0).unwrap();
            assert!(!made.own(), "made by the engine");
            assert_eq!(unwrap_again(&mesh, Vec3::ONE, made.resolution, made.texels_per_metre), Some(made));
        }
    }

    #[test]
    fn a_big_object_gets_fewer_texels_to_a_metre() {
        let floor = Plane3d::default().mesh().size(200.0, 200.0).build();
        let made = unwrap(&floor, Vec3::ONE, 16.0).unwrap();
        assert!(made.resolution <= MOST_RESOLUTION && made.texels_per_metre < 16.0, "{made:?}");
        let small = unwrap(&Plane3d::default().mesh().size(0.01, 0.01).build(), Vec3::ONE, 16.0).unwrap();
        assert_eq!(small.resolution, LEAST_RESOLUTION);
    }

    #[test]
    fn each_texel_shows_its_place_on_the_model() {
        // A floor 2 m square, 16 texels to a metre.
        let floor = Plane3d::default().mesh().size(2.0, 2.0).build();
        let made = unwrap(&floor, Vec3::ONE, 16.0).unwrap();
        let at = Affine3A::from_translation(Vec3::new(10.0, 1.0, 0.0));
        let texels = texels_of(&floor, &made, &at);
        let side = made.resolution as usize;
        assert_eq!(texels.len(), side * side);
        let shown: Vec<Texel> = texels.iter().flatten().copied().collect();
        // 32 by 32 texels on it, and the half texel past its edges.
        assert!((32 * 32..=34 * 34).contains(&shown.len()), "{}", shown.len());
        assert!(shown.iter().all(|t| t.normal == Vec3::Y && (t.at.y - 1.0).abs() < 1e-5));
        assert!(shown.iter().all(|t| (t.at.x - 10.0).abs() <= 1.0 && t.at.z.abs() <= 1.0), "on the floor, in from its edges");
        let near = shown.iter().min_by(|a, b| a.at.distance(Vec3::new(9.0, 1.0, -1.0)).total_cmp(&b.at.distance(Vec3::new(9.0, 1.0, -1.0)))).unwrap();
        assert!(near.at.distance(Vec3::new(9.0, 1.0, -1.0)) < 0.05, "a texel at its corner: {:?}", near.at);
        // Texels around the floor's piece show nothing.
        assert!(texels.iter().any(Option::is_none));
    }

    #[test]
    fn rows_fill_a_square_and_say_when_they_dont_fit() {
        let boxes = [UVec2::new(3, 2), UVec2::new(2, 2), UVec2::new(1, 1)];
        assert_eq!(in_rows(boxes.into_iter(), 5), Some(vec![UVec2::ZERO, UVec2::new(3, 0), UVec2::new(0, 2)]));
        assert_eq!(in_rows(boxes.into_iter(), 4), Some(vec![UVec2::ZERO, UVec2::new(0, 2), UVec2::new(2, 2)]));
        assert_eq!(in_rows(boxes.into_iter(), 2), None);
    }
}
