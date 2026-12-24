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
    triangles: Vec<[Vec3; 3]>,
}

pub const CURVED: u32 = u32::MAX;

impl FaceMap {
    pub fn build(mesh: &RenderMesh) -> Self {
        let mut map = Self::default();
        let mut by_plane: HashMap<(i32, i32, i32, i64), u32> = HashMap::new();
        for tri in mesh.indices.chunks_exact(3) {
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
            let key = ((normal.x * 2000.0).round() as i32, (normal.y * 2000.0).round() as i32, (normal.z * 2000.0).round() as i32, (offset * 200.0).round() as i64);
            let id = *by_plane.entry(key).or_insert_with(|| {
                map.faces.push(Face { normal, offset });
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
