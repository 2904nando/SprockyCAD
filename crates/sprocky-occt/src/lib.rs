//! The Open CASCADE backend. All OCCT-specific code lives in this one crate.

use sprocky_core::{BodyProps, BoolOp, Frame, Kernel, Loop, Profile, RenderMesh, Segment, Vec2, Vec3};
use cadrum::{Boundary, DVec3, Edge, SceneOption, Solid, Tessellation};
use std::io::Write;

#[derive(Default, Clone, Copy)]
pub struct OcctKernel;

fn v(a: Vec3) -> DVec3 {
    DVec3::new(a[0], a[1], a[2])
}

fn tidy(x: f64) -> f64 {
    (x * 1e6).round() / 1e6 + 0.0
}

fn at(frame: &Frame, p: Vec2) -> DVec3 {
    v(frame.to_3d(p))
}

fn loop_edges(frame: &Frame, l: &Loop) -> Result<Vec<Edge>, cadrum::Error> {
    match l {
        Loop::Rect { min, max } => {
            let corners = [at(frame, *min), at(frame, [max[0], min[1]]), at(frame, *max), at(frame, [min[0], max[1]])];
            Edge::polygon(&corners)
        }
        Loop::Circle { center, radius } => Ok(vec![Edge::circle(*radius, v(frame.normal))?.translate(at(frame, *center))]),
        Loop::Polygon { points } => {
            let pts: Vec<DVec3> = points.iter().map(|p| at(frame, *p)).collect();
            Edge::polygon(&pts)
        }
        Loop::Spline { points } => {
            let pts: Vec<DVec3> = points.iter().map(|p| at(frame, *p)).collect();
            Ok(vec![Edge::bspline(&pts, Boundary::Periodic)?])
        }
        Loop::Path { start, segments } => path_edges(frame, start, segments, true),
    }
}

/// Edges along a chain of lines, arcs and splines; `close` adds a line back to the start if needed.
fn path_edges(frame: &Frame, start: &Vec2, segments: &[Segment], close: bool) -> Result<Vec<Edge>, cadrum::Error> {
    {
        {
            let mut edges = Vec::with_capacity(segments.len() + 1);
            let mut cursor = *start;
            for segment in segments {
                match segment {
                    Segment::Line { to } => {
                        edges.push(Edge::line(at(frame, cursor), at(frame, *to))?);
                        cursor = *to;
                    }
                    Segment::Arc { via, to } => {
                        edges.push(Edge::arc_3pts(at(frame, cursor), at(frame, *via), at(frame, *to))?);
                        cursor = *to;
                    }
                    Segment::Spline { through, to } => {
                        let mut pts = vec![at(frame, cursor)];
                        pts.extend(through.iter().map(|p| at(frame, *p)));
                        pts.push(at(frame, *to));
                        edges.push(Edge::bspline(&pts, Boundary::NotAKnot)?);
                        cursor = *to;
                    }
                }
            }
            let gap = ((cursor[0] - start[0]).powi(2) + (cursor[1] - start[1]).powi(2)).sqrt();
            if close && gap > 1e-9 {
                edges.push(Edge::line(at(frame, cursor), at(frame, *start))?);
            }
            Ok(edges)
        }
    }
}

impl Kernel for OcctKernel {
    type Solid = Solid;

    fn extrude(&self, frame: &Frame, profile: &Profile, vector: Vec3) -> Result<Solid, String> {
        let mut edges = loop_edges(frame, &profile.outer).map_err(|e| format!("outer loop: {e:?}"))?;
        for (i, hole) in profile.holes.iter().enumerate() {
            edges.extend(loop_edges(frame, hole).map_err(|e| format!("hole {}: {e:?}", i + 1))?);
        }
        Solid::extrude(&edges, v(vector)).map_err(|e| format!("{e:?}"))
    }

    fn revolve(&self, frame: &Frame, profile: &Profile, origin: Vec3, direction: Vec3, angle: f64) -> Result<Solid, String> {
        let mut edges = loop_edges(frame, &profile.outer).map_err(|e| format!("outer loop: {e:?}"))?;
        for (i, hole) in profile.holes.iter().enumerate() {
            edges.extend(loop_edges(frame, hole).map_err(|e| format!("hole {}: {e:?}", i + 1))?);
        }
        Solid::revolve(&edges, v(origin), v(direction), angle).map_err(|e| format!("{e:?}"))
    }

    fn shell(&self, solid: &Solid, thickness: f64, open: &[Vec3]) -> Result<Solid, String> {
        let mut faces = Vec::new();
        for point in open {
            let p = v(*point);
            let best = solid.iter_face().map(|f| (f, (f.project(p).0 - p).length())).min_by(|a, b| a.1.total_cmp(&b.1));
            match best {
                Some((face, gap)) if gap < 0.05 => {
                    // Not by id: the two ends of an extrusion give their faces the same one.
                    if !faces.iter().any(|f: &&cadrum::Face| std::ptr::eq(*f, face)) {
                        faces.push(face);
                    }
                }
                _ => return Err(format!("no face passes through ({}, {}, {})", tidy(point[0]), tidy(point[1]), tidy(point[2]))),
            }
        }
        // Negative: the walls grow inward, so the outside keeps its size.
        solid.shell(-thickness, faces).map_err(|e| format!("{e:?}"))
    }

    fn rotate(&self, solid: &Solid, origin: Vec3, axis: Vec3, angle: f64) -> Solid {
        solid.clone().rotate(v(origin), v(axis), angle)
    }
    fn mirror(&self, solid: &Solid, point: Vec3, normal: Vec3) -> Solid {
        solid.mirror(v(point), v(normal))
    }
    fn copy(&self, solid: &Solid) -> Solid {
        solid.clone()
    }

    fn sweep(&self, frame: &Frame, profile: &Profile, path_frame: &Frame, start: Vec2, segments: &[Segment], closed: bool) -> Result<Solid, String> {
        let outline = loop_edges(frame, &profile.outer).map_err(|e| format!("profile: {e:?}"))?;
        let spine = path_edges(path_frame, &start, segments, closed).map_err(|e| format!("path: {e:?}"))?;
        // The profile keeps its angle to the path as it goes round bends.
        Solid::sweep(&outline, &spine, cadrum::Frame::Torsion).map_err(|e| format!("{e:?}"))
    }

    fn loft(&self, sections: &[(Frame, Profile)], ruled: bool) -> Result<Solid, String> {
        let mut wires = Vec::new();
        for (i, (frame, profile)) in sections.iter().enumerate() {
            wires.push(loop_edges(frame, &profile.outer).map_err(|e| format!("section {}: {e:?}", i + 1))?);
        }
        Solid::loft(wires.iter().map(|w| w.iter()), ruled).map_err(|e| format!("{e:?}"))
    }

    fn boolean(&self, a: &Solid, b: &Solid, op: BoolOp) -> Result<Solid, String> {
        let result: Result<Solid, cadrum::Error> = match op {
            BoolOp::Union => (a + b).build(),
            BoolOp::Subtract => (a - b).build(),
            BoolOp::Intersect => (a * b).build(),
        };
        let solid = result.map_err(|e| match e {
            cadrum::Error::NotOne(n) => format!("the result is {n} solids, expected exactly 1"),
            other => format!("{other:?}"),
        })?;
        // Merge faces that the boolean left split (coplanar neighbours); keep the raw result if healing fails.
        Ok(solid.clean().unwrap_or(solid))
    }

    fn translate(&self, solid: Solid, by: Vec3) -> Solid {
        solid.translate(v(by))
    }

    fn trim(&self, solid: &Solid, point: Vec3, keep: Vec3) -> Result<Solid, String> {
        let normal = v(keep).normalize();
        // Whichever way the kernel fills a half-space, use the one that holds the side to keep.
        let mut half = Solid::half_space(v(point), normal);
        if !half.contains(v(point) + normal) {
            half = Solid::half_space(v(point), -normal);
        }
        self.boolean(solid, &half, BoolOp::Intersect)
    }

    fn blend(&self, solid: &Solid, near: &[Vec3], size: f64, round: bool) -> Result<Solid, String> {
        let mut chosen: Vec<&Edge> = Vec::new();
        for point in near {
            let p = v(*point);
            let best = solid.iter_edge().map(|e| (e, (e.project(p).0 - p).length())).min_by(|a, b| a.1.total_cmp(&b.1));
            match best {
                Some((edge, gap)) if gap < 0.05 => {
                    // Not by id: the two ends of an extrusion give their edges the same one.
                    if !chosen.iter().any(|e| std::ptr::eq(*e, edge)) {
                        chosen.push(edge);
                    }
                }
                _ => return Err(format!("no edge passes through ({}, {}, {})", tidy(point[0]), tidy(point[1]), tidy(point[2]))),
            }
        }
        let result = if round { solid.fillet_edges(size, chosen) } else { solid.chamfer_edges(size, chosen) };
        result.map_err(|e| format!("{e:?}"))
    }

    fn reattach(&self, before: &Solid, after: &Solid, points: &[Vec3], faces: bool) -> Vec<Vec3> {
        // For a point: the nearest spot on each edge (or face) of a body, and which way it runs (or faces) there.
        let nearest = |solid: &Solid, p: DVec3| -> Vec<(DVec3, DVec3)> { if faces { solid.iter_face().map(|f| f.project(p)).collect() } else { solid.iter_edge().map(|e| e.project(p)).collect() } };
        points
            .iter()
            .map(|point| {
                let p = v(*point);
                let now = nearest(after, p);
                if now.iter().any(|(at, _)| (*at - p).length() < 0.05) {
                    return *point; // still there
                }
                let Some((_, way)) = nearest(before, p).into_iter().find(|(at, _)| (*at - p).length() < 0.05) else { return *point };
                // The one that runs the same way (an edge has no front or back; a face does) and is nearest.
                let same = |other: &DVec3| if faces { other.normalize_or_zero().dot(way.normalize_or_zero()) > 0.985 } else { other.normalize_or_zero().dot(way.normalize_or_zero()).abs() > 0.985 };
                let mut like: Vec<(f64, DVec3)> = now.iter().filter(|(_, w)| same(w)).map(|(at, _)| ((*at - p).length(), *at)).collect();
                like.sort_by(|a, b| a.0.total_cmp(&b.0));
                match like.as_slice() {
                    // Two equally near: no telling which was meant.
                    [first, second, ..] if second.0 - first.0 < 1e-6 => *point,
                    [first, ..] => [first.1.x, first.1.y, first.1.z],
                    [] => *point,
                }
            })
            .collect()
    }

    fn props(&self, solid: &Solid) -> BodyProps {
        let [min, max] = solid.bounding_box();
        let c = solid.center();
        BodyProps {
            volume: solid.volume(),
            area: solid.area(),
            center_of_mass: [c.x, c.y, c.z],
            // OCCT pads the box by its tolerance; round that noise away.
            bbox_min: [tidy(min.x), tidy(min.y), tidy(min.z)],
            bbox_max: [tidy(max.x), tidy(max.y), tidy(max.z)],
            faces: solid.iter_face().count(),
            edges: solid.iter_edge().count(),
        }
    }

    fn measure(&self, solid: &Solid) -> BodyProps {
        let mut props = self.props(solid);
        let [min, max] = solid.bounding_box();
        let (mut volume, mut c) = (props.volume, DVec3::from(props.center_of_mass));
        // The kernel's own integration is exact for flat and round faces but can be a
        // percent or two out on faces bounded by splines. A fine triangulation is never
        // exact but never far out either, so it is used as a check: where the two
        // disagree by more than the triangulation could be wrong, it wins.
        let size = (max - min).length();
        let fine = Tessellation { deflection_linear: (size * 1e-4).max(1e-5), deflection_angular: 0.05, relative_linear: false };
        if let Ok(mesh) = Solid::mesh([solid], fine) {
            let (mut v6, mut moment) = (0.0, DVec3::ZERO);
            for t in mesh.indices.chunks_exact(3) {
                let (p, q, r) = (mesh.vertices[t[0]], mesh.vertices[t[1]], mesh.vertices[t[2]]);
                let d = p.dot(q.cross(r));
                v6 += d;
                moment += (p + q + r) * d;
            }
            let from_mesh = (v6 / 6.0).abs();
            if from_mesh > 1e-12 && ((volume - from_mesh) / from_mesh).abs() > 3e-3 {
                volume = from_mesh;
                c = moment / (4.0 * v6);
            }
        }
        props.volume = volume;
        props.center_of_mass = [c.x, c.y, c.z];
        props
    }

    fn tessellate(&self, solid: &Solid, tolerance: f64) -> Result<RenderMesh, String> {
        let options = Tessellation { deflection_linear: tolerance, deflection_angular: 0.2, relative_linear: false };
        let mesh = Solid::mesh([solid], options).map_err(|e| format!("{e:?}"))?;
        let f = |v: &DVec3| [v.x as f32, v.y as f32, v.z as f32];
        // Number faces 0, 1, 2... in the order they first appear.
        let mut face_index = std::collections::HashMap::new();
        let triangle_faces = mesh
            .face_ids
            .iter()
            .map(|id| {
                let next = face_index.len() as u32;
                *face_index.entry(*id).or_insert(next)
            })
            .collect();
        // Edge polylines are separated by NaN points; turn them into plain segments.
        let (mut edges, mut edge_ids, mut edge) = (Vec::new(), Vec::new(), 0u32);
        for pair in mesh.edges.windows(2) {
            if pair[0].is_nan() {
                edge += 1;
            } else if !pair[1].is_nan() {
                edges.push(f(&pair[0]));
                edges.push(f(&pair[1]));
                edge_ids.push(edge);
            }
        }
        Ok(RenderMesh {
            positions: mesh.vertices.iter().map(f).collect(),
            normals: mesh.normals.iter().map(f).collect(),
            indices: mesh.indices.iter().map(|i| *i as u32).collect(),
            triangle_faces,
            edges,
            edge_ids,
        })
    }

    fn write_stl(&self, solid: &Solid, tolerance: f64, mut out: &mut dyn Write) -> Result<(), String> {
        let options = Tessellation { deflection_linear: tolerance, deflection_angular: 0.35, relative_linear: false };
        let mesh = Solid::mesh([solid], options).map_err(|e| format!("{e:?}"))?;
        mesh.write_stl(&mut out).map_err(|e| format!("{e:?}"))
    }

    fn write_step(&self, solid: &Solid, mut out: &mut dyn Write) -> Result<(), String> {
        Solid::write_step([solid], &mut out, Default::default()).map_err(|e| format!("{e:?}"))
    }

    fn write_png(&self, solid: &Solid, view: Vec3, size: [usize; 2], mut out: &mut dyn Write) -> Result<(), String> {
        let mesh = Solid::mesh([solid], Tessellation::default()).map_err(|e| format!("{e:?}"))?;
        // Any direction is a fair one to look from, straight along an axis included; none is the usual three-quarter view.
        let view = v(view).try_normalize().unwrap_or(DVec3::new(1.0, 0.8, 1.0).normalize());
        // Y is up, as in the app. Looking straight down or up, the front of the part is at the bottom of the picture.
        let up = if view.cross(DVec3::Y).length() < 1e-6 { -DVec3::Z * view.y.signum() } else { DVec3::Y };
        let scene = mesh.scene(SceneOption { view, up, hidden_edges: false, shading: true });
        scene.write_png(size, &mut out).map_err(|e| format!("{e:?}"))
    }
}
