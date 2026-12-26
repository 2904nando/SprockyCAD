//! What a wireframe needs beyond the body's real edges: the outlines of its
//! curved faces, which depend on where it is seen from, and without the seams
//! that a kernel leaves down the side of every cylinder.

use glam::Vec3;
use sprocky_core::RenderMesh;
use std::collections::HashMap;

/// A point as a key, so that corners at the same place are found together.
fn key(p: Vec3) -> [i64; 3] {
    [(p.x as f64 * 2000.0).round() as i64, (p.y as f64 * 2000.0).round() as i64, (p.z as f64 * 2000.0).round() as i64]
}

fn triangles(mesh: &RenderMesh) -> impl Iterator<Item = ([Vec3; 3], u32)> + '_ {
    mesh.indices.chunks_exact(3).enumerate().map(|(i, t)| ([0, 1, 2].map(|k| Vec3::from(mesh.positions[t[k] as usize])), mesh.triangle_faces.get(i).copied().unwrap_or(0)))
}

/// Take out the seams: edges with the same face on both sides, such as the line a
/// kernel runs down a cylinder where its surface starts and ends. They are not
/// edges of the shape, and are neither drawn nor picked.
pub fn without_seams(mesh: &mut RenderMesh) {
    // Which faces have each line between two corners as a side of one of their triangles.
    // (Faces are told apart by the triangles on either side of a line, not by what touches its ends:
    // the two flat ends of an extrusion carry the same number.)
    let mut faces_on: HashMap<([i64; 3], [i64; 3]), Vec<u32>> = HashMap::new();
    for (corners, face) in triangles(mesh) {
        for k in 0..3 {
            let (a, b) = (key(corners[k]), key(corners[(k + 1) % 3]));
            faces_on.entry(if a <= b { (a, b) } else { (b, a) }).or_default().push(face);
        }
    }
    // An edge is a seam when, all along it, the triangles on both sides belong to one face.
    let mut seam: HashMap<u32, bool> = HashMap::new();
    for (k, pair) in mesh.edges.chunks_exact(2).enumerate() {
        let Some(id) = mesh.edge_ids.get(k) else { continue };
        let (a, b) = (key(Vec3::from(pair[0])), key(Vec3::from(pair[1])));
        // Where the edge's pieces are not sides of triangles there is no telling; keep the edge.
        let lonely = faces_on.get(&if a <= b { (a, b) } else { (b, a) }).is_some_and(|on| on.len() >= 2 && on.iter().all(|f| *f == on[0]));
        seam.entry(*id).and_modify(|s| *s &= lonely).or_insert(lonely);
    }
    if !seam.values().any(|s| *s) {
        return;
    }
    let (mut edges, mut ids) = (vec![], vec![]);
    for (k, pair) in mesh.edges.chunks_exact(2).enumerate() {
        let id = mesh.edge_ids.get(k).copied().unwrap_or(u32::MAX);
        if !seam.get(&id).copied().unwrap_or(false) {
            edges.extend_from_slice(pair);
            ids.push(id);
        }
    }
    mesh.edges = edges;
    mesh.edge_ids = ids;
}

/// Lines that may be part of a curved face's outline: each is shared by two triangles of
/// one face that do not lie in one plane, given with the way each of the two faces.
pub fn candidates(mesh: &RenderMesh) -> Vec<(Vec3, Vec3, Vec3, Vec3)> {
    // For each line of a face (by its two ends): its ends, and the normal of each triangle on it.
    let mut lines: HashMap<([i64; 3], [i64; 3], u32), (Vec3, Vec3, Vec<Vec3>)> = HashMap::new();
    for (corners, face) in triangles(mesh) {
        let normal = (corners[1] - corners[0]).cross(corners[2] - corners[0]).normalize_or_zero();
        if normal == Vec3::ZERO {
            continue;
        }
        for k in 0..3 {
            let (a, b) = (corners[k], corners[(k + 1) % 3]);
            let (ka, kb) = (key(a), key(b));
            let ends = if ka <= kb { (ka, kb, face) } else { (kb, ka, face) };
            lines.entry(ends).or_insert((a, b, vec![])).2.push(normal);
        }
    }
    lines
        .into_values()
        .filter_map(|(a, b, sides)| match sides.as_slice() {
            // Flat together: never an outline. (This also drops the diagonals a kernel puts across flat strips.)
            [one, other] if one.dot(*other) < 0.99995 => Some((a, b, *one, *other)),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sprocky_core::{Command, Engine};
    use sprocky_occt::OcctKernel;

    fn mesh_of(commands: &[&str]) -> RenderMesh {
        let mut engine = Engine::new(OcctKernel);
        for command in commands {
            assert!(engine.apply(serde_json::from_str::<Command>(command).unwrap()).ok, "{command}");
        }
        engine.render_mesh(0.02).unwrap().unwrap()
    }

    fn edge_count(mesh: &RenderMesh) -> usize {
        let mut ids = mesh.edge_ids.clone();
        ids.sort();
        ids.dedup();
        ids.len()
    }

    #[test]
    fn a_cylinder_loses_its_seam_and_gains_an_outline() {
        let mut pin = mesh_of(&[
            r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"circle","center":[0,0],"radius":5}}]}}"#,
            r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":30},"op":"add"}}"#,
        ]);
        assert_eq!(edge_count(&pin), 3, "two rims and the seam down the side");
        without_seams(&mut pin);
        assert_eq!(edge_count(&pin), 2, "the seam is gone; the rims stay");
        assert!(pin.edges.chunks_exact(2).all(|p| (p[0][2] - p[1][2]).abs() < 1e-4), "what is left runs around, not along");

        // The side offers a line at every step around; none on the flat ends.
        let lines = candidates(&pin);
        assert!(lines.len() >= 24, "{}", lines.len());
        assert!(lines.iter().all(|(a, b, ..)| (a.z - b.z).abs() > 29.0), "each runs the length of the pin");
        // Seen from the side (+x), exactly two of them are on the outline: the top and bottom of the silhouette.
        let from = Vec3::X;
        let outline: Vec<_> = lines.iter().filter(|(_, _, na, nb)| na.dot(from) * nb.dot(from) < 0.0).collect();
        assert_eq!(outline.len(), 2);
        assert!(outline.iter().all(|(a, ..)| a.x.abs() < 1.0 && (a.y.abs() - 5.0).abs() < 0.2), "at y = ±5, where the surface turns away: {outline:?}");
        // Seen along its axis nothing on the side is an outline: the rims are.
        assert_eq!(lines.iter().filter(|(_, _, na, nb)| na.dot(Vec3::Z) * nb.dot(Vec3::Z) < 0.0).count(), 0);
    }

    #[test]
    fn real_edges_are_kept() {
        // A plate with a hole: twelve straight edges, two rims and the hole's seam. Only the seam goes.
        let mut plate = mesh_of(&[
            r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[0,0],"max":[60,40]},"holes":[{"type":"circle","center":[20,20],"radius":5}]}]}}"#,
            r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":10},"op":"add"}}"#,
        ]);
        let before = edge_count(&plate);
        without_seams(&mut plate);
        assert_eq!((before, edge_count(&plate)), (15, 14));
        // The flat faces offer no outlines; the hole's wall does.
        let lines = candidates(&plate);
        assert!(!lines.is_empty() && lines.iter().all(|(a, b, ..)| ((a.truncate() - glam::Vec2::new(20.0, 20.0)).length() - 5.0).abs() < 0.05 && (a.z - b.z).abs() > 9.0));

        // A rounded corner keeps the two lines where the round meets the flats: different faces lie either side.
        let mut rounded = mesh_of(&[
            r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[0,0],"max":[60,40]}}]}}"#,
            r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":10},"op":"add"}}"#,
            r#"{"cmd":"add","feature":{"id":"f","type":"fillet","edges":[[60,0,5]],"radius":4}}"#,
        ]);
        let before = edge_count(&rounded);
        without_seams(&mut rounded);
        assert_eq!(edge_count(&rounded), before, "a fillet has no seam, and its tangent edges are real");
    }
}
