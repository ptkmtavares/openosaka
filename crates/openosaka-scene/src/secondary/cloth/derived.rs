//! The links of a cloth that lists none, derived from the triangles and the seams of its geometry.
use std::collections::HashMap;

use openosaka_content::{GeometryDef, MaterialDef};
use openosaka_core::math;

use super::SourceVertex;
use crate::secondary::links::{ClothPair, SEAM_REST_LENGTH};
use crate::{SceneError, error::contract};

/// The links of a cloth that lists none (`ClothDef::groups` empty): the edges of the triangles of its geometry, each once,
/// and a zero-length link from every vertex to the first one that sits at the same place (within [`SEAM_REST_LENGTH`]) and
/// skins the same way (same bones and weights, so the two are one point of the body at every pose). An exporter splits the
/// vertices at UV seams and hard edges; the weld keeps the copies from tearing apart, as the source's own seam rule does for
/// its zero-length links. One link per copy (a star around the first), not one per pair: a thousand vertices in one place
/// stay a thousand links. A weld is `(copy, first)` and flagged `welded`, so `copy_short_seams` puts every copy on the first
/// one (a junction of three or more copies ends on one point, with the first never moved) and the link rests at zero in world
/// units; [`SEAM_REST_LENGTH`] is compared with the vertex positions as stored, in the units of the mesh, the same units for
/// every garment. The triangle edges come first, each once with `a < b`, then the welds sorted by copy, so the same mesh always
/// gives the same solver. Runs once, at load: a hash grid of [`SEAM_REST_LENGTH`] cells, so linear in the vertices (the mod
/// builder caps them).
pub(super) fn derived_pairs(
    geometry: &GeometryDef,
    material: &MaterialDef,
    vertices: &[SourceVertex],
) -> Result<Vec<ClothPair>, SceneError> {
    let count = vertices.len();
    let mut links: Vec<(usize, usize)> = Vec::new();
    let mut welds: Vec<(usize, usize)> = Vec::new();
    for triangle in geometry.triangles() {
        let [a, b, c] = triangle.map(|index| index as usize);
        if a.max(b).max(c) >= count {
            return Err(contract(format!(
                "{}/{}: type{} cloth triangle ({a},{b},{c}) exceeds {count} source vertices",
                material.name, geometry.name, material.source_type
            )));
        }
        links.extend([(a, b), (b, c), (a, c)].map(|(x, y)| (x.min(y), x.max(y))));
    }
    let together = |a: &SourceVertex, b: &SourceVertex| {
        a.lanes == b.lanes
            && a.bones == b.bones
            && a.weights == b.weights
            && math::length(math::sub(a.position, b.position)) <= SEAM_REST_LENGTH
    };
    let mut cells: HashMap<[i64; 3], Vec<usize>> = HashMap::with_capacity(count);
    for (index, vertex) in vertices.iter().enumerate() {
        let cell = vertex.position.map(|axis| (axis / SEAM_REST_LENGTH).floor() as i64);
        let first = (-1..=1)
            .flat_map(|x| {
                (-1..=1).flat_map(move |y| {
                    (-1..=1)
                        .map(move |z| [cell[0].saturating_add(x), cell[1].saturating_add(y), cell[2].saturating_add(z)])
                })
            })
            .filter_map(|near| cells.get(&near)?.iter().copied().find(|&other| together(&vertices[other], vertex)))
            .min();
        if let Some(first) = first {
            welds.push((index, first));
        }
        cells.entry(cell).or_default().push(index);
    }
    links.sort_unstable();
    links.dedup();
    // A weld replaces the triangle edge between the same two vertices (one link, not two).
    links.retain(|&(a, b)| welds.binary_search(&(b, a)).is_err());
    if links.is_empty() && welds.is_empty() {
        return Err(contract(format!(
            "{}/{}: type{} cloth lists no groups and its geometry has no triangle to link the {count} vertices by",
            material.name, geometry.name, material.source_type
        )));
    }
    let pair = |(a, b), welded| ClothPair { a, b, weight: 0.5, rest_length: 0.0, welded };
    Ok(links.into_iter().map(|link| pair(link, false)).chain(welds.into_iter().map(|link| pair(link, true))).collect())
}

#[cfg(test)]
mod tests {
    use openosaka_content::{GeometryDef, MaterialDef, PrimitiveMode, physics::ClothProfile};
    use openosaka_core::math::{self, Vec3};

    use super::super::{ClothFrame, DynamicCloth};
    use crate::secondary::DEFAULT_FORCE;
    use crate::secondary::fixtures::{cloth_fixture, far_parents, identity_with_x, vertex, vertex_bytes};

    /// A type 7 cloth with no `groups`, drawn as `mode` over `indices`.
    fn derived_fixture(rows: &[[f32; 15]], mode: PrimitiveMode, indices: &[u16]) -> (GeometryDef, MaterialDef) {
        let (mut geometry, material) = cloth_fixture(&vertex_bytes(rows), &[]);
        geometry.mode = mode;
        geometry.index_bytes = indices.iter().flat_map(|index| index.to_le_bytes()).collect();
        geometry.index_count = indices.len() as u32;
        (geometry, material)
    }

    fn links(cloth: &DynamicCloth) -> Vec<(usize, usize)> {
        let mut all: Vec<_> = cloth.pairs.iter().map(|pair| (pair.a.min(pair.b), pair.a.max(pair.b))).collect();
        all.sort_unstable();
        all
    }

    /// The number of connected components of the graph of `links` over `count` points.
    fn components(count: usize, links: &[(usize, usize)]) -> usize {
        let mut root: Vec<usize> = (0..count).collect();
        fn find(root: &mut [usize], mut at: usize) -> usize {
            while root[at] != at {
                root[at] = root[root[at]];
                at = root[at];
            }
            at
        }
        for &(a, b) in links {
            let (a, b) = (find(&mut root, a), find(&mut root, b));
            root[a] = b;
        }
        (0..count).filter(|&point| find(&mut root, point) == point).count()
    }

    /// A hem point (it weighs the dynamic bone: loose) and a waist point (pinned to the body) at `position`.
    fn hem(position: Vec3) -> [f32; 15] {
        vertex(position, [0.5, 0.5, 0.0], [0, 1, 0])
    }

    fn waist(position: Vec3) -> [f32; 15] {
        vertex(position, [1.0, 0.0, 0.0], [1, 0, 0])
    }

    #[test]
    fn a_cloth_without_groups_links_the_edges_of_its_triangles_once_in_order() {
        let rows = [
            waist([0.0, 1.0, 0.0]),
            hem([0.0, 0.0, 0.0]),
            hem([1.0, 0.0, 0.0]),
            waist([1.0, 1.0, 0.0]),
            waist([2.0, 1.0, 0.0]),
        ];
        // Independent triangles: the diagonal is shared, the last triangle repeats a vertex and is dropped.
        let (geometry, material) = derived_fixture(&rows, PrimitiveMode::Triangles, &[0, 1, 2, 0, 2, 3, 3, 3, 4]);
        let cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        assert_eq!(links(&cloth), [(0, 1), (0, 2), (0, 3), (1, 2), (2, 3)]);
        assert!(cloth.pairs.iter().all(|pair| pair.weight == 0.5), "the source weight of every link");
        // A strip with a degenerate bridge (what the base garments draw): (0,1,2), (2,1,3), two degenerate ones, (3,2,4).
        let (geometry, material) = derived_fixture(&rows, PrimitiveMode::TriangleStrip, &[0, 1, 2, 3, 3, 2, 4]);
        let cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        assert_eq!(links(&cloth), [(0, 1), (0, 2), (1, 2), (1, 3), (2, 3), (2, 4), (3, 4)]);
    }

    /// Two quads side by side whose shared edge an exporter split for the UV map: the vertices 4 and 7 repeat 1 and 2.
    fn seam_split_rows() -> [[f32; 15]; 8] {
        [
            hem([0.0, 0.0, 0.0]),
            hem([1.0, 0.0, 0.0]),
            waist([1.0, 1.0, 0.0]),
            waist([0.0, 1.0, 0.0]),
            hem([1.0, 0.0, 0.0]),
            hem([2.0, 0.0, 0.0]),
            waist([2.0, 1.0, 0.0]),
            waist([1.0, 1.0, 0.0]),
        ]
    }

    const SEAM_SPLIT_TRIANGLES: [u16; 12] = [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];

    #[test]
    fn a_seam_split_strip_is_one_welded_component_with_zero_length_links_between_the_copies() {
        let (geometry, material) = derived_fixture(&seam_split_rows(), PrimitiveMode::Triangles, &SEAM_SPLIT_TRIANGLES);
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let all = links(&cloth);
        let welds = [(1, 4), (2, 7)];
        assert!(welds.iter().all(|weld| all.contains(weld)), "each copy is linked to its first: {all:?}");
        let without: Vec<_> = all.iter().copied().filter(|link| !welds.contains(link)).collect();
        assert_eq!(components(8, &without), 2, "the triangles alone leave the two quads apart");
        assert_eq!(components(8, &all), 1, "the welds make one cloth");
        // The welds rest at zero length once the cloth is seeded, which is what keeps the copies together.
        let palettes = [math::identity(); 2];
        cloth.initialize(&palettes).unwrap();
        for &(a, b) in &welds {
            let pair = cloth.pairs.iter().find(|pair| (pair.b, pair.a) == (a, b)).unwrap();
            assert_eq!(pair.rest_length, 0.0, "link {a}-{b}");
        }
        let mut force = DEFAULT_FORCE;
        for update in 0..60 {
            let sway = [math::identity(), identity_with_x((update as f32 * 0.2).sin() * 3.0)];
            cloth.update(ClothFrame { palettes: &sway, parents: far_parents(), elapsed_ms: 16.7 }, &mut force).unwrap();
        }
        let points = cloth.current_points();
        assert!(points.iter().flatten().all(|value| value.is_finite()), "{points:?}");
        for (copy, original) in [(4, 1), (7, 2)] {
            let apart = math::length(math::sub(points[copy], points[original]));
            assert!(apart < 1.0, "vertex {copy} stays welded to {original}: {apart}");
        }
    }

    /// Five vertices: three copies (0, 1, 2) of one point of the hem, all skinned alike, and two waist points; every copy has its own
    /// triangle, as an exporter splits a vertex that three UV islands meet at.
    fn junction_of_three() -> (GeometryDef, MaterialDef) {
        let place = [0.0, 0.0, 0.0];
        let rows = [hem(place), hem(place), hem(place), waist([1.0, 1.0, 0.0]), waist([-1.0, 1.0, 0.0])];
        derived_fixture(&rows, PrimitiveMode::Triangles, &[0, 3, 4, 1, 3, 4, 2, 3, 4])
    }

    #[test]
    fn three_copies_at_a_junction_all_end_on_the_first() {
        let (geometry, material) = junction_of_three();
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let all = links(&cloth);
        assert!(all.contains(&(0, 1)) && all.contains(&(0, 2)), "a star around the first copy: {all:?}");
        let mut force = DEFAULT_FORCE;
        let palettes = [math::identity(); 2];
        cloth.initialize(&palettes).unwrap();
        for update in 0..40 {
            let sway = [math::identity(), identity_with_x((update as f32 * 0.3).sin() * 2.0)];
            cloth.update(ClothFrame { palettes: &sway, parents: far_parents(), elapsed_ms: 16.7 }, &mut force).unwrap();
            let points = cloth.current_points();
            assert_eq!((points[1], points[2]), (points[0], points[0]), "update {update}: the copies are one point");
        }
    }

    /// The weld threshold is read in the units of the mesh, and a weld rests at zero in world units whatever the scale of the
    /// actor: two copies 0.005 apart in the mesh are 0.08 apart in a world 16 times larger, and must still end together.
    #[test]
    fn a_weld_holds_in_a_world_larger_than_the_mesh() {
        let rows = [hem([0.0; 3]), hem([0.005, 0.0, 0.0]), waist([1.0, 1.0, 0.0]), waist([-1.0, 1.0, 0.0])];
        let (geometry, material) = derived_fixture(&rows, PrimitiveMode::Triangles, &[0, 2, 3, 1, 2, 3]);
        let mut cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        assert!(links(&cloth).contains(&(0, 1)), "the copies are welded: {:?}", links(&cloth));
        let big = |x: f32| {
            let mut matrix = math::identity();
            (matrix[0], matrix[5], matrix[10], matrix[12]) = (16.0, 16.0, 16.0, x);
            matrix
        };
        cloth.initialize(&[big(0.0); 2]).unwrap();
        let mut force = DEFAULT_FORCE;
        for update in 0..20 {
            let sway = [big(0.0), big((update as f32 * 0.3).sin())];
            cloth.update(ClothFrame { palettes: &sway, parents: far_parents(), elapsed_ms: 16.7 }, &mut force).unwrap();
        }
        let points = cloth.current_points();
        assert_eq!(points[1], points[0], "the copy sits on the first although the world is 16 times the mesh");
    }

    #[test]
    fn only_vertices_that_sit_together_and_skin_alike_are_welded() {
        let mut rows = seam_split_rows();
        // A copy that weighs another bone is another point (the exporter never writes one), and so is one 0.02 away.
        rows[4] = vertex([1.0, 0.0, 0.0], [0.25, 0.75, 0.0], [0, 1, 0]);
        rows[7][0] += 0.02;
        let (geometry, material) = derived_fixture(&rows, PrimitiveMode::Triangles, &SEAM_SPLIT_TRIANGLES);
        let cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        let all = links(&cloth);
        assert!(!all.contains(&(1, 4)) && !all.contains(&(2, 7)), "{all:?}");
        assert_eq!(components(8, &all), 2);
        // Across the edge of a hash cell (0.01): 0.0002 apart is the same point, 0.0202 is not.
        let rows =
            [waist([0.009_9, 0.0, 0.0]), waist([0.010_1, 0.0, 0.0]), waist([0.030_1, 0.0, 0.0]), hem([0.5, 1.0, 0.0])];
        let (geometry, material) = derived_fixture(&rows, PrimitiveMode::Triangles, &[0, 3, 2]);
        let cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        assert_eq!(links(&cloth), [(0, 1), (0, 2), (0, 3), (2, 3)]);
    }

    #[test]
    fn many_vertices_in_one_place_get_one_link_each_not_a_clique() {
        let rows = vec![waist([0.0; 3]); 600];
        let (geometry, material) = derived_fixture(&rows, PrimitiveMode::Triangles, &[0, 1, 2]);
        let cloth = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).unwrap();
        // The three edges of the triangle, and the first vertex of the place linked to each of the other 597.
        assert_eq!(cloth.pairs.len(), 3 + 597, "a star around the first vertex of the place");
    }

    #[test]
    fn a_cloth_without_groups_and_without_a_triangle_is_refused() {
        let rows = [hem([0.0; 3]), waist([1.0, 0.0, 0.0]), waist([0.0, 1.0, 0.0])];
        for (indices, what) in [(&[][..], "no index"), (&[0, 0, 1][..], "only a degenerate triangle")] {
            let (geometry, material) = derived_fixture(&rows, PrimitiveMode::Triangles, indices);
            assert!(DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).is_err(), "{what}");
        }
        let (geometry, material) = derived_fixture(&rows, PrimitiveMode::Triangles, &[0, 1, 3]);
        let message = DynamicCloth::new(&geometry, &material, &ClothProfile::skirt()).err().unwrap().to_string();
        assert!(message.contains("exceeds"), "an index past the vertices: {message}");
    }
}
