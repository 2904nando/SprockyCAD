//! Finding the flat faces of the body in its display mesh, so they can be
//! pointed at, highlighted and sketched on.
//!
//! The kernel's own face numbers are not unique per face, so faces are found
//! here: triangles that lie in the same plane and face the same way form one
//! flat face. Everything curved is lumped together as "not flat".

use glam::Vec3;
use sprocky_core::{Plane, RenderMesh};
use std::collections::HashMap;

pub struct Face {
    /// Outward unit normal.
    pub normal: Vec3,
    /// Distance of the plane from the model origin along the normal.
    pub offset: f32,
}

#[derive(Default)]
pub struct FaceMap {
    /// A face number for every triangle. `CURVED` marks triangles on curved surfaces.
    pub triangle_face: Vec<u32>,
    pub faces: Vec<Face>,
    pub triangles: Vec<[Vec3; 3]>,
    /// For each face, the group its triangles came from (the part, in an assembly).
    pub face_group: Vec<u32>,
}

pub const CURVED: u32 = u32::MAX;

/// The edges of the body as drawn, for pointing at them and for naming them
/// to the kernel by a point that lies on them.
#[derive(Default)]
pub struct EdgeMap {
    segments: Vec<(u32, Vec3, Vec3)>,
}

impl EdgeMap {
    pub fn build(mesh: &RenderMesh) -> Self {
        let segments = mesh.edges.chunks_exact(2).zip(&mesh.edge_ids).map(|(pair, id)| (*id, Vec3::from(pair[0]), Vec3::from(pair[1]))).collect();
        Self { segments }
    }

    /// The edge within `reach` of `pos` on screen. Of several, the one nearest the viewer.
    /// `project` maps a model point to the screen; `depth` says how far from the viewer it is.
    pub fn pick(&self, project: impl Fn(Vec3) -> Option<[f32; 2]>, depth: impl Fn(Vec3) -> f32, pos: [f32; 2], reach: f32) -> Option<u32> {
        let mut best: Option<(f32, u32)> = None;
        for (id, a, b) in &self.segments {
            let (Some(sa), Some(sb)) = (project(*a), project(*b)) else { continue };
            let (ab, ap) = ([sb[0] - sa[0], sb[1] - sa[1]], [pos[0] - sa[0], pos[1] - sa[1]]);
            let len2 = ab[0] * ab[0] + ab[1] * ab[1];
            let t = if len2 < 1e-6 { 0.0 } else { ((ap[0] * ab[0] + ap[1] * ab[1]) / len2).clamp(0.0, 1.0) };
            let gap = ((ap[0] - ab[0] * t).powi(2) + (ap[1] - ab[1] * t).powi(2)).sqrt();
            if gap < reach {
                let d = depth(*a + (*b - *a) * t);
                if d.is_finite() && best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, *id));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Every edge, each as its run of straight pieces.
    pub fn all(&self) -> Vec<Vec<(Vec3, Vec3)>> {
        let mut by_edge: std::collections::BTreeMap<u32, Vec<(Vec3, Vec3)>> = Default::default();
        for (id, a, b) in &self.segments {
            by_edge.entry(*id).or_default().push((*a, *b));
        }
        by_edge.into_values().collect()
    }

    /// The corners of the body: where an edge ends. Each with an edge that ends there. (A circle has none.)
    pub fn corners(&self) -> Vec<(Vec3, u32)> {
        let mut ends: Vec<(Vec3, u32)> = vec![];
        for run in self.all_with_ids() {
            let (id, pieces) = run;
            let (Some(first), Some(last)) = (pieces.first(), pieces.last()) else { continue };
            if first.0.distance(last.1) < 1e-4 {
                continue; // closed: it has no ends
            }
            for end in [first.0, last.1] {
                if !ends.iter().any(|(at, _)| at.distance(end) < 1e-4) {
                    ends.push((end, id));
                }
            }
        }
        ends
    }

    fn all_with_ids(&self) -> Vec<(u32, Vec<(Vec3, Vec3)>)> {
        let mut by_edge: std::collections::BTreeMap<u32, Vec<(Vec3, Vec3)>> = Default::default();
        for (id, a, b) in &self.segments {
            by_edge.entry(*id).or_default().push((*a, *b));
        }
        by_edge.into_iter().collect()
    }

    pub fn lines(&self, id: u32) -> impl Iterator<Item = (Vec3, Vec3)> + '_ {
        self.segments.iter().filter(move |s| s.0 == id).map(|s| (s.1, s.2))
    }

    /// A point that lies on the edge and on no other: how the edge is named in a feature.
    pub fn point_on(&self, id: u32) -> Option<[f64; 3]> {
        let lines: Vec<(Vec3, Vec3)> = self.lines(id).collect();
        let middle = lines.get(lines.len() / 2)?;
        // A straight edge is one piece, and its middle is exactly on it. On a curved
        // edge the pieces cut corners, but the points where they join are exact.
        let p = if lines.len() == 1 { (middle.0 + middle.1) * 0.5 } else { middle.0 };
        Some([p.x as f64, p.y as f64, p.z as f64])
    }

    /// The edge a stored point refers to.
    pub fn find(&self, point: [f64; 3]) -> Option<u32> {
        let p = Vec3::new(point[0] as f32, point[1] as f32, point[2] as f32);
        let gap = |a: Vec3, b: Vec3| {
            let ab = b - a;
            let t = if ab.length_squared() < 1e-12 { 0.0 } else { ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) };
            (a + ab * t).distance(p)
        };
        self.segments.iter().map(|(id, a, b)| (gap(*a, *b), *id)).filter(|(g, _)| *g < 0.02).min_by(|a, b| a.0.total_cmp(&b.0)).map(|b| b.1)
    }
}

impl FaceMap {
    pub fn build(mesh: &RenderMesh) -> Self {
        Self::build_with(mesh, &[])
    }

    /// As `build`, but triangles in different groups never share a face, even in the same plane.
    pub fn build_with(mesh: &RenderMesh, group: &[u32]) -> Self {
        let mut map = Self::default();
        let mut by_plane: HashMap<(i32, i32, i32, i64, u32), u32> = HashMap::new();
        for (index, tri) in mesh.indices.chunks_exact(3).enumerate() {
            let owner = group.get(index).copied().unwrap_or(0);
            let p: Vec<Vec3> = tri.iter().map(|i| Vec3::from(mesh.positions[*i as usize])).collect();
            let n: Vec<Vec3> = tri.iter().map(|i| Vec3::from(mesh.normals[*i as usize]).normalize_or_zero()).collect();
            map.triangles.push([p[0], p[1], p[2]]);
            let geometric = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
            // On a flat face every corner has the same normal; on a curved one they fan out.
            let flat = geometric != Vec3::ZERO && n[0].dot(n[1]) > 0.99995 && n[0].dot(n[2]) > 0.99995 && n[0].dot(geometric).abs() > 0.9999;
            if !flat {
                map.triangle_face.push(CURVED);
                continue;
            }
            let normal = if geometric.dot(n[0]) < 0.0 { -geometric } else { geometric };
            let offset = normal.dot(p[0]);
            let key = ((normal.x * 2000.0).round() as i32, (normal.y * 2000.0).round() as i32, (normal.z * 2000.0).round() as i32, (offset * 200.0).round() as i64, owner);
            let id = *by_plane.entry(key).or_insert_with(|| {
                map.faces.push(Face { normal, offset });
                map.face_group.push(owner);
                map.faces.len() as u32 - 1
            });
            map.triangle_face.push(id);
        }
        map
    }

    /// The first thing a ray hits: its face number (or `CURVED`) and how far along the ray.
    pub fn pick(&self, origin: Vec3, dir: Vec3) -> Option<(u32, f32)> {
        let mut best: Option<(u32, f32)> = None;
        for (k, [a, b, c]) in self.triangles.iter().enumerate() {
            let (e1, e2) = (*b - *a, *c - *a);
            let h = dir.cross(e2);
            let det = e1.dot(h);
            if det.abs() < 1e-9 {
                continue;
            }
            let s = origin - *a;
            let u = s.dot(h) / det;
            let q = s.cross(e1);
            let v = dir.dot(q) / det;
            if u < 0.0 || v < 0.0 || u + v > 1.0 {
                continue;
            }
            let t = e2.dot(q) / det;
            if t > 1e-4 && best.is_none_or(|(_, bt)| t < bt) {
                best = Some((self.triangle_face[k], t));
            }
        }
        best
    }

    /// The first triangle a ray hits, by its number, and how far along the ray.
    pub fn pick_triangle(&self, origin: Vec3, dir: Vec3) -> Option<(usize, f32)> {
        let mut best: Option<(usize, f32)> = None;
        for (k, [a, b, c]) in self.triangles.iter().enumerate() {
            let (e1, e2) = (*b - *a, *c - *a);
            let h = dir.cross(e2);
            let det = e1.dot(h);
            if det.abs() < 1e-9 {
                continue;
            }
            let s = origin - *a;
            let u = s.dot(h) / det;
            let q = s.cross(e1);
            let v = dir.dot(q) / det;
            if u < 0.0 || v < 0.0 || u + v > 1.0 {
                continue;
            }
            let t = e2.dot(q) / det;
            if t > 1e-4 && best.is_none_or(|(_, bt)| t < bt) {
                best = Some((k, t));
            }
        }
        best
    }

    /// A point on the face, to name it by.
    pub fn point_on(&self, face: u32) -> Option<[f64; 3]> {
        let k = self.triangle_face.iter().position(|f| *f == face)?;
        let c = (self.triangles[k][0] + self.triangles[k][1] + self.triangles[k][2]) / 3.0;
        Some([c.x as f64, c.y as f64, c.z as f64])
    }

    /// A sketch plane lying on a flat face, looking at it from outside. Its
    /// origin is the model origin dropped onto the face, so sketch coordinates
    /// line up with the model's axes wherever that is possible.
    pub fn sketch_plane(&self, face: u32) -> Option<Plane> {
        let f = self.faces.get(face as usize)?;
        let clean = |v: f32| if v.abs() < 1e-6 { 0.0 } else { (v as f64 * 1e6).round() / 1e6 };
        let n = f.normal;
        let x = if n.y.abs() > 0.999 { Vec3::X } else { Vec3::Y.cross(n).normalize() };
        let origin = n * f.offset;
        Some(Plane::Custom { origin: [clean(origin.x), clean(origin.y), clean(origin.z)], x_axis: [clean(x.x), clean(x.y), clean(x.z)], normal: [clean(n.x), clean(n.y), clean(n.z)] })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit cube from 0 to 10, two triangles a side, plus one triangle with fanned-out normals.
    fn cube() -> RenderMesh {
        let mut mesh = RenderMesh::default();
        let sides: [(Vec3, Vec3, Vec3); 6] = [(Vec3::Z, Vec3::X, Vec3::Y), (-Vec3::Z, -Vec3::X, Vec3::Y), (Vec3::X, -Vec3::Z, Vec3::Y), (-Vec3::X, Vec3::Z, Vec3::Y), (Vec3::Y, Vec3::X, -Vec3::Z), (-Vec3::Y, Vec3::X, Vec3::Z)];
        for (n, x, y) in sides {
            let c = Vec3::splat(5.0) + n * 5.0;
            let base = mesh.positions.len() as u32;
            for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                mesh.positions.push((c + x * a * 5.0 + y * b * 5.0).into());
                mesh.normals.push(n.into());
            }
            mesh.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        let base = mesh.positions.len() as u32;
        mesh.positions.extend([[20.0, 0.0, 0.0], [21.0, 0.0, 0.0], [20.0, 1.0, 0.0]]);
        mesh.normals.extend([[0.0, 0.0, 1.0], [0.6, 0.0, 0.8], [0.0, 0.6, 0.8]]);
        mesh.indices.extend([base, base + 1, base + 2]);
        mesh
    }

    #[test]
    fn edges_are_picked_and_named_by_a_point_on_them() {
        let mut mesh = RenderMesh::default();
        // A straight edge along X at the front, another behind it, and a two-piece curved one.
        mesh.edges = vec![[0.0, 0.0, 10.0], [10.0, 0.0, 10.0], [0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 5.0, 0.0], [3.0, 7.0, 0.0], [3.0, 7.0, 0.0], [6.0, 5.0, 0.0]];
        mesh.edge_ids = vec![0, 1, 2, 2];
        let map = EdgeMap::build(&mesh);
        // Looking down -Z: both straight edges are under the pointer, and the front one wins.
        let project = |p: Vec3| Some([p.x * 10.0, p.y * 10.0]);
        let depth = |p: Vec3| 100.0 - p.z;
        assert_eq!(map.pick(project, depth, [50.0, 2.0], 6.0), Some(0));
        assert_eq!(map.pick(project, depth, [30.0, 68.0], 6.0), Some(2));
        assert_eq!(map.pick(project, depth, [50.0, 30.0], 6.0), None);
        assert_eq!(map.point_on(0), Some([5.0, 0.0, 10.0]));
        assert_eq!(map.point_on(2), Some([3.0, 7.0, 0.0]), "where two pieces of a curved edge join");
        assert_eq!(map.find([5.0, 0.0, 10.0]), Some(0));
        assert_eq!(map.find([5.0, 3.0, 10.0]), None);
    }

    #[test]
    fn flat_faces_are_found_and_picked() {
        let map = FaceMap::build(&cube());
        assert_eq!(map.faces.len(), 6);
        assert_eq!(map.triangle_face.iter().filter(|f| **f == CURVED).count(), 1);
        // Looking down -Z from in front of the cube hits the front face (z = 10), not the back.
        let (face, t) = map.pick(Vec3::new(5.0, 5.0, 50.0), -Vec3::Z).unwrap();
        assert!((t - 40.0).abs() < 1e-4);
        let f = &map.faces[face as usize];
        assert!(f.normal.distance(Vec3::Z) < 1e-6 && (f.offset - 10.0).abs() < 1e-5);
        assert!(map.pick(Vec3::new(50.0, 50.0, 50.0), -Vec3::Z).is_none());
        assert_eq!(map.pick(Vec3::new(20.2, 0.2, 5.0), -Vec3::Z).unwrap().0, CURVED);

        // The sketch plane sits on the face, faces outward, and keeps X to the right.
        let Plane::Custom { origin, x_axis, normal } = map.sketch_plane(face).unwrap() else { panic!() };
        assert_eq!((origin, x_axis, normal), ([0.0, 0.0, 10.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]));
        // On the top face, "up" in the sketch points away from the viewer standing in front.
        let (top, _) = map.pick(Vec3::new(5.0, 50.0, 5.0), -Vec3::Y).unwrap();
        let frame = map.sketch_plane(top).unwrap().frame().unwrap();
        assert_eq!((frame.origin, frame.x, frame.normal), ([0.0, 10.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]));
        assert!((frame.y[2] + 1.0).abs() < 1e-9);
    }
}
