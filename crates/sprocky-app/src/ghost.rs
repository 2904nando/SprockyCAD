//! What changed between two versions of a body, triangle by triangle, so
//! changes under review can be tinted: new surface where material was added,
//! and surface laid bare where material was cut away.

use glam::Vec3;
use sprocky_core::RenderMesh;
use std::collections::HashMap;

pub const SAME: u8 = 0;
pub const ADDED: u8 = 1;
pub const REMOVED: u8 = 2;

fn triangles(mesh: &RenderMesh) -> Vec<[Vec3; 3]> {
    mesh.indices.chunks_exact(3).map(|t| [0, 1, 2].map(|k| Vec3::from(mesh.positions[t[k] as usize]))).collect()
}

/// The closest point of triangle `t` to `p`.
fn closest(p: Vec3, [a, b, c]: [Vec3; 3]) -> Vec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}

/// Triangles sorted into boxes of space, to find the ones near a point quickly.
struct Grid<'a> {
    triangles: &'a [[Vec3; 3]],
    cell: f32,
    cells: HashMap<[i32; 3], Vec<u32>>,
    /// Triangles too big to be worth sorting: always checked.
    large: Vec<u32>,
}

impl<'a> Grid<'a> {
    fn new(triangles: &'a [[Vec3; 3]], reach: f32) -> Self {
        let (low, high) = triangles.iter().flatten().fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
        let cell = ((high - low).max_element() / 24.0).max(reach * 4.0).max(1e-4);
        let mut grid = Self { triangles, cell, cells: HashMap::new(), large: vec![] };
        for (i, t) in triangles.iter().enumerate() {
            let (a, b) = (grid.key(t[0].min(t[1]).min(t[2]) - reach), grid.key(t[0].max(t[1]).max(t[2]) + reach));
            if (0..3).map(|k| (b[k] - a[k] + 1) as i64).product::<i64>() > 512 {
                grid.large.push(i as u32);
                continue;
            }
            for x in a[0]..=b[0] {
                for y in a[1]..=b[1] {
                    for z in a[2]..=b[2] {
                        grid.cells.entry([x, y, z]).or_default().push(i as u32);
                    }
                }
            }
        }
        grid
    }

    fn key(&self, p: Vec3) -> [i32; 3] {
        (p / self.cell).floor().as_ivec3().to_array()
    }

    /// Is `p` on the surface, within `reach`, where the surface faces the way `normal` does?
    fn has(&self, p: Vec3, normal: Vec3, reach: f32) -> bool {
        let near = self.cells.get(&self.key(p)).map(Vec::as_slice).unwrap_or_default();
        near.iter().chain(&self.large).any(|i| {
            let t = self.triangles[*i as usize];
            closest(p, t).distance_squared(p) <= reach * reach && (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero().dot(normal).abs() > 0.7
        })
    }
}

/// Is `p` inside the closed surface? Counts how often a ray from it crosses.
pub fn inside(p: Vec3, triangles: &[[Vec3; 3]]) -> bool {
    // A direction unlikely to run along any face or through any edge of a modelled part.
    let dir = Vec3::new(0.5377, 0.7071, 0.4592).normalize();
    let mut crossings = 0;
    for [a, b, c] in triangles {
        let (e1, e2) = (*b - *a, *c - *a);
        let h = dir.cross(e2);
        let det = e1.dot(h);
        if det.abs() < 1e-12 {
            continue;
        }
        let s = p - *a;
        let u = s.dot(h) / det;
        let q = s.cross(e1);
        let v = dir.dot(q) / det;
        if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && e2.dot(q) / det > 1e-6 {
            crossings += 1;
        }
    }
    crossings % 2 == 1
}

/// For each triangle of `after`: unchanged, added, or laid bare by a cut.
/// `tolerance` is how far the triangles may stray from the true surface.
pub fn diff(before: &RenderMesh, after: &RenderMesh, tolerance: f32) -> Vec<u8> {
    let (old, new) = (triangles(before), triangles(after));
    let reach = tolerance * 2.5 + 1e-3;
    let grid = Grid::new(&old, reach);
    // Ray tests against every old triangle are the costly part: past this many, call the rest "added".
    let mut budget: usize = 150_000_000;
    new.iter()
        .enumerate()
        .map(|(i, t)| {
            let centre = (t[0] + t[1] + t[2]) / 3.0;
            let normal = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
            // The middle and a point near each corner must lie on the old surface: a face only partly there is new.
            if [centre, t[0].lerp(centre, 0.2), t[1].lerp(centre, 0.2), t[2].lerp(centre, 0.2)].iter().all(|p| grid.has(*p, normal, reach)) {
                return SAME;
            }
            if budget < old.len() {
                return ADDED;
            }
            budget -= old.len();
            // Step off the surface into the open: if that spot was inside the old body, material was taken away here.
            let outward = Vec3::from(after.normals[after.indices[i * 3] as usize]).normalize_or_zero();
            if inside(centre + outward * (reach * 2.0).max(0.02), &old) {
                REMOVED
            } else {
                ADDED
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sprocky_core::{Command, Engine};
    use sprocky_occt::OcctKernel;

    fn area(mesh: &RenderMesh, kinds: &[u8], kind: u8) -> f32 {
        triangles(mesh).iter().zip(kinds).filter(|(_, k)| **k == kind).map(|(t, _)| (t[1] - t[0]).cross(t[2] - t[0]).length() / 2.0).sum()
    }

    #[test]
    fn a_cut_shows_as_removed_and_a_boss_as_added() {
        let mut engine = Engine::new(OcctKernel);
        let send = |engine: &mut Engine<OcctKernel>, json: &str| assert!(engine.apply(serde_json::from_str::<Command>(json).unwrap()).ok, "{json}");
        send(&mut engine, r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[0,0],"max":[60,40]}}]}}"#);
        send(&mut engine, r#"{"cmd":"add","feature":{"id":"plate","type":"extrude","sketch":"s","extent":{"type":"blind","distance":10},"op":"add"}}"#);
        let plate = engine.render_mesh(0.02).unwrap().unwrap();
        assert!(diff(&plate, &plate, 0.02).iter().all(|k| *k == SAME), "nothing changed");

        // A 20 x 20 pocket 4 deep: its four walls and floor are laid bare; the rest is as it was.
        send(&mut engine, r#"{"cmd":"add","feature":{"id":"s2","type":"sketch","plane":{"offset":{"plane":"xy","distance":10}},"profiles":[{"outer":{"type":"rect","min":[10,10],"max":[30,30]}}]}}"#);
        send(&mut engine, r#"{"cmd":"add","feature":{"id":"pocket","type":"extrude","sketch":"s2","extent":{"type":"blind","distance":4},"op":"cut","reverse":true}}"#);
        let pocketed = engine.render_mesh(0.02).unwrap().unwrap();
        let kinds = diff(&plate, &pocketed, 0.02);
        assert!((area(&pocketed, &kinds, REMOVED) - (400.0 + 4.0 * 80.0)).abs() < 1.0, "floor and walls: {}", area(&pocketed, &kinds, REMOVED));
        assert_eq!(area(&pocketed, &kinds, ADDED), 0.0);

        // A round boss 15 tall on top: its side and top are added. The ring of plate around it is unchanged.
        send(&mut engine, r#"{"cmd":"add","feature":{"id":"s3","type":"sketch","plane":{"offset":{"plane":"xy","distance":10}},"profiles":[{"outer":{"type":"circle","center":[45,20],"radius":8}}]}}"#);
        send(&mut engine, r#"{"cmd":"add","feature":{"id":"boss","type":"extrude","sketch":"s3","extent":{"type":"blind","distance":15},"op":"add"}}"#);
        let bossed = engine.render_mesh(0.02).unwrap().unwrap();
        let kinds = diff(&pocketed, &bossed, 0.02);
        let expected = std::f32::consts::PI * 64.0 + 2.0 * std::f32::consts::PI * 8.0 * 15.0;
        assert!((area(&bossed, &kinds, ADDED) - expected).abs() < expected * 0.02, "top and side: {} vs {expected}", area(&bossed, &kinds, ADDED));
        assert_eq!(area(&bossed, &kinds, REMOVED), 0.0);
        // Against the bare plate, both show at once.
        let kinds = diff(&plate, &bossed, 0.02);
        assert!(area(&bossed, &kinds, REMOVED) > 700.0 && area(&bossed, &kinds, ADDED) > 900.0);
    }
}
