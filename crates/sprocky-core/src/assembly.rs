//! Assemblies: parts placed in space and held together by mates.
//!
//! An assembly lists its parts (each a part file, with a position and
//! orientation) and the mates between them. A mate ties a place on one part to
//! a place on another: a point, an axis (a straight edge or the centre line of
//! a hole or shaft) or a plane (a flat face). [`solve`] moves the parts that
//! are not fixed, as little as it can, until every mate holds, and says how
//! much freedom is left.

use serde::{Deserialize, Serialize};

pub type V3 = [f64; 3];
/// A rotation as a unit quaternion `[w, x, y, z]`.
pub type Quat = [f64; 4];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Assembly {
    #[serde(default)]
    pub parts: Vec<Instance>,
    #[serde(default)]
    pub mates: Vec<Mate>,
}

/// One part in the assembly. The same file may be used more than once.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Instance {
    pub id: String,
    /// The part's file, relative to the assembly's folder.
    pub file: String,
    /// Stays where it is; the other parts are moved to it. An assembly needs at least one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fixed: bool,
    #[serde(default)]
    pub position: V3,
    #[serde(default = "upright")]
    pub rotation: Quat,
}

fn upright() -> Quat {
    [1.0, 0.0, 0.0, 0.0]
}

/// A place on a part, in the part's own coordinates.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Place {
    /// A corner, or the centre of a hole's rim.
    Point { at: V3 },
    /// A straight edge, or the centre line of a hole or shaft: a point on it and its direction.
    Axis { at: V3, direction: V3 },
    /// A flat face: a point on it and the direction it faces, out of the material.
    Plane { at: V3, normal: V3 },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    /// The id of the part in the assembly.
    pub part: usize,
    pub place: Place,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MateKind {
    /// The two places meet: point on point, point on edge, point on face, edge on
    /// edge, edge in face, or face against face. Two faces meet facing each
    /// other unless `flip` is set, when they face the same way (flush).
    Coincident {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        flip: bool,
    },
    /// Two axes share one line: a shaft in a hole.
    Concentric,
    Parallel,
    Perpendicular,
    /// The two places are `value` apart. Between two faces or two axes they are also kept parallel.
    Distance { value: f64 },
    /// The directions of the two places make this angle, in degrees.
    Angle { value: f64 },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Mate {
    pub id: String,
    #[serde(flatten)]
    pub kind: MateKind,
    pub a: Anchor,
    pub b: Anchor,
}

/// How the solve went.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Report {
    /// Every mate holds.
    pub solved: bool,
    /// Ways the parts can still move. Zero when the assembly is fully held.
    pub freedom: usize,
    /// Mates that could not be met, with how far off each is (mm, or a fraction of a turn for directions).
    pub unmet: Vec<(String, f64)>,
    /// Mates that ask for something that makes no sense for the places they join.
    pub invalid: Vec<(String, String)>,
}

// --- vectors and rotations ---------------------------------------------------

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l < 1e-12 {
        [0.0, 0.0, 1.0]
    } else {
        scale(a, 1.0 / l)
    }
}

pub fn quat_mul(a: Quat, b: Quat) -> Quat {
    [
        a[0] * b[0] - a[1] * b[1] - a[2] * b[2] - a[3] * b[3],
        a[0] * b[1] + a[1] * b[0] + a[2] * b[3] - a[3] * b[2],
        a[0] * b[2] - a[1] * b[3] + a[2] * b[0] + a[3] * b[1],
        a[0] * b[3] + a[1] * b[2] - a[2] * b[1] + a[3] * b[0],
    ]
}

/// Turn `v` by `q`.
pub fn rotate(q: Quat, v: V3) -> V3 {
    let u = [q[1], q[2], q[3]];
    let t = scale(cross(u, v), 2.0);
    add(add(v, scale(t, q[0])), cross(u, t))
}

/// The rotation by `angle` radians about `axis`.
pub fn quat_about(axis: V3, angle: f64) -> Quat {
    let (s, c) = (angle / 2.0).sin_cos();
    let a = unit(axis);
    [c, a[0] * s, a[1] * s, a[2] * s]
}

fn normalized(q: Quat) -> Quat {
    let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if l < 1e-12 {
        upright()
    } else {
        [q[0] / l, q[1] / l, q[2] / l, q[3] / l]
    }
}

/// A small turn given as a vector: its direction is the axis, its length the angle.
fn small_turn(w: V3) -> Quat {
    let angle = dot(w, w).sqrt();
    if angle < 1e-12 {
        upright()
    } else {
        quat_about(w, angle)
    }
}

impl Instance {
    /// Where a point of the part is in the assembly.
    pub fn point(&self, p: V3) -> V3 {
        add(rotate(self.rotation, p), self.position)
    }
    /// Which way a direction of the part points in the assembly.
    pub fn direction(&self, d: V3) -> V3 {
        rotate(self.rotation, d)
    }
}

// --- what each mate asks for -------------------------------------------------

/// A place in the assembly's coordinates: where it is, and its direction if it has one.
#[derive(Clone, Copy)]
enum World {
    Point(V3),
    Axis(V3, V3),
    Plane(V3, V3),
}

fn world(part: &Instance, place: &Place) -> World {
    match place {
        Place::Point { at } => World::Point(part.point(*at)),
        Place::Axis { at, direction } => World::Axis(part.point(*at), unit(part.direction(*direction))),
        Place::Plane { at, normal } => World::Plane(part.point(*at), unit(part.direction(*normal))),
    }
}

fn direction_of(w: &World) -> Option<V3> {
    match w {
        World::Point(_) => None,
        World::Axis(_, d) | World::Plane(_, d) => Some(*d),
    }
}

/// How far a point is off a line, as a vector (zero when on it).
fn off_line(p: V3, at: V3, d: V3) -> V3 {
    let r = sub(p, at);
    sub(r, scale(d, dot(r, d)))
}

/// Lengths are in mm; directions are scaled up to compare with them, so that a
/// degree of misalignment matters about as much as a millimetre at arm's length.
const ARM: f64 = 50.0;

/// What is left over when the mate does not hold; all zeros when it does. `Err` when the mate makes no sense for these places.
fn residual(kind: &MateKind, a: World, b: World) -> Result<Vec<f64>, String> {
    use World::*;
    let v = |x: V3| x.to_vec();
    let parallel = |da: V3, db: V3| v(scale(cross(da, db), ARM));
    let join = |mut x: Vec<f64>, y: Vec<f64>| {
        x.extend(y);
        x
    };
    Ok(match (kind, a, b) {
        (MateKind::Coincident { .. }, Point(p), Point(q)) => v(sub(p, q)),
        (MateKind::Coincident { .. }, Point(p), Axis(at, d)) | (MateKind::Coincident { .. }, Axis(at, d), Point(p)) => v(off_line(p, at, d)),
        (MateKind::Coincident { .. }, Point(p), Plane(at, n)) | (MateKind::Coincident { .. }, Plane(at, n), Point(p)) => vec![dot(sub(p, at), n)],
        (MateKind::Coincident { .. } | MateKind::Concentric, Axis(pa, da), Axis(pb, db)) => join(parallel(da, db), v(off_line(pa, pb, db))),
        (MateKind::Coincident { .. }, Axis(pa, da), Plane(pb, n)) | (MateKind::Coincident { .. }, Plane(pb, n), Axis(pa, da)) => vec![dot(da, n) * ARM, dot(sub(pa, pb), n)],
        (MateKind::Coincident { flip }, Plane(pa, na), Plane(pb, nb)) => {
            // Faces that touch look at each other; flush faces look the same way.
            let facing = if *flip { sub(na, nb) } else { add(na, nb) };
            join(v(scale(facing, ARM)), vec![dot(sub(pa, pb), nb)])
        }
        (MateKind::Concentric, _, _) => return Err("concentric joins two axes: straight edges, or the centre lines of holes and shafts".into()),
        (MateKind::Parallel, a, b) => match (direction_of(&a), direction_of(&b)) {
            (Some(da), Some(db)) => match (a, b) {
                // An edge is parallel to a face when it lies along it.
                (Axis(..), Plane(..)) | (Plane(..), Axis(..)) => vec![dot(da, db) * ARM],
                _ => parallel(da, db),
            },
            _ => return Err("parallel needs two edges, axes or faces".into()),
        },
        (MateKind::Perpendicular, a, b) => match (direction_of(&a), direction_of(&b)) {
            (Some(da), Some(db)) => match (a, b) {
                (Axis(..), Plane(..)) | (Plane(..), Axis(..)) => parallel(da, db),
                _ => vec![dot(da, db) * ARM],
            },
            _ => return Err("perpendicular needs two edges, axes or faces".into()),
        },
        (MateKind::Distance { value }, Point(p), Point(q)) => vec![dot(sub(p, q), sub(p, q)).sqrt() - value],
        (MateKind::Distance { value }, Point(p), Plane(at, n)) | (MateKind::Distance { value }, Plane(at, n), Point(p)) => vec![dot(sub(p, at), n) - value],
        (MateKind::Distance { value }, Point(p), Axis(at, d)) | (MateKind::Distance { value }, Axis(at, d), Point(p)) => {
            let off = off_line(p, at, d);
            vec![dot(off, off).sqrt() - value]
        }
        (MateKind::Distance { value }, Plane(pa, na), Plane(pb, nb)) => join(v(scale(add(na, nb), ARM)), vec![dot(sub(pa, pb), nb) - value]),
        (MateKind::Distance { value }, Axis(pa, da), Axis(pb, db)) => {
            let off = off_line(pa, pb, db);
            join(parallel(da, db), vec![dot(off, off).sqrt() - value])
        }
        (MateKind::Distance { value }, Axis(pa, da), Plane(pb, n)) | (MateKind::Distance { value }, Plane(pb, n), Axis(pa, da)) => vec![dot(da, n) * ARM, dot(sub(pa, pb), n) - value],
        (MateKind::Angle { value }, a, b) => match (direction_of(&a), direction_of(&b)) {
            (Some(da), Some(db)) => vec![(dot(da, db) - value.to_radians().cos()) * ARM],
            _ => return Err("an angle needs two edges, axes or faces".into()),
        },
    })
}

// --- solving -----------------------------------------------------------------

fn all_residuals(assembly: &Assembly, parts: &[Instance]) -> Vec<f64> {
    let _ = assembly;
    assembly.mates.iter().flat_map(|m| match (parts.get(m.a.part), parts.get(m.b.part)) {
        (Some(a), Some(b)) => residual(&m.kind, world(a, &m.a.place), world(b, &m.b.place)).unwrap_or_default(),
        _ => vec![],
    }).collect()
}

/// Move each free part by six numbers: a shift, and a small turn about its own position (scaled by ARM).
fn nudged(parts: &[Instance], free: &[usize], x: &[f64]) -> Vec<Instance> {
    let mut moved = parts.to_vec();
    for (k, &i) in free.iter().enumerate() {
        let s = &x[k * 6..k * 6 + 6];
        moved[i].position = add(parts[i].position, [s[0], s[1], s[2]]);
        moved[i].rotation = normalized(quat_mul(small_turn([s[3] / ARM, s[4] / ARM, s[5] / ARM]), parts[i].rotation));
    }
    moved
}

/// Solve `a x = b` for a small symmetric positive matrix, in place. False if it is singular.
fn solve_square(a: &mut [f64], b: &mut [f64], n: usize) -> bool {
    for col in 0..n {
        let pivot = (col..n).max_by(|i, j| a[i * n + col].abs().total_cmp(&a[j * n + col].abs())).unwrap_or(col);
        if a[pivot * n + col].abs() < 1e-14 {
            return false;
        }
        if pivot != col {
            for k in 0..n {
                a.swap(col * n + k, pivot * n + k);
            }
            b.swap(col, pivot);
        }
        for row in col + 1..n {
            let f = a[row * n + col] / a[col * n + col];
            if f != 0.0 {
                for k in col..n {
                    a[row * n + k] -= f * a[col * n + k];
                }
                b[row] -= f * b[col];
            }
        }
    }
    for row in (0..n).rev() {
        let mut sum = b[row];
        for k in row + 1..n {
            sum -= a[row * n + k] * b[k];
        }
        b[row] = sum / a[row * n + row];
    }
    true
}

/// How many independent rows a matrix has.
fn rank(j: &mut [f64], m: usize, n: usize) -> usize {
    let mut row = 0;
    for col in 0..n {
        if row == m {
            break;
        }
        let pivot = (row..m).max_by(|a, b| j[a * n + col].abs().total_cmp(&j[b * n + col].abs())).unwrap_or(row);
        if j[pivot * n + col].abs() < 1e-7 {
            continue;
        }
        for k in 0..n {
            j.swap(row * n + k, pivot * n + k);
        }
        for r in row + 1..m {
            let f = j[r * n + col] / j[row * n + col];
            for k in col..n {
                j[r * n + k] -= f * j[row * n + k];
            }
        }
        row += 1;
    }
    row
}

fn jacobian(assembly: &Assembly, parts: &[Instance], free: &[usize], base: &[f64]) -> Vec<f64> {
    let (m, n) = (base.len(), free.len() * 6);
    let mut j = vec![0.0; m * n];
    let step = 1e-6;
    let mut x = vec![0.0; n];
    for col in 0..n {
        x[col] = step;
        let moved = all_residuals(assembly, &nudged(parts, free, &x));
        x[col] = 0.0;
        for row in 0..m {
            j[row * n + col] = (moved[row] - base[row]) / step;
        }
    }
    j
}

/// Move the free parts until the mates hold, moving them as little as possible.
/// With no part fixed, the first is treated as fixed.
pub fn solve(assembly: &mut Assembly) -> Report {
    let mut invalid = vec![];
    for mate in &assembly.mates {
        match (assembly.parts.get(mate.a.part), assembly.parts.get(mate.b.part)) {
            (Some(a), Some(b)) if mate.a.part != mate.b.part => {
                if let Err(why) = residual(&mate.kind, world(a, &mate.a.place), world(b, &mate.b.place)) {
                    invalid.push((mate.id.clone(), why));
                }
            }
            (Some(_), Some(_)) => invalid.push((mate.id.clone(), "a mate joins two different parts".into())),
            _ => invalid.push((mate.id.clone(), "it names a part that is not in the assembly".into())),
        }
    }
    let anchored = assembly.parts.iter().any(|p| p.fixed);
    let free: Vec<usize> = assembly.parts.iter().enumerate().filter(|(i, p)| !(p.fixed || (!anchored && *i == 0))).map(|(i, _)| i).collect();
    let n = free.len() * 6;
    let mut parts = assembly.parts.clone();
    let mut damping = 1e-6;
    let mut r = all_residuals(assembly, &parts);
    let norm = |r: &[f64]| r.iter().map(|v| v * v).sum::<f64>().sqrt();
    for _ in 0..200 {
        if norm(&r) < 1e-9 || n == 0 || r.is_empty() {
            break;
        }
        let m = r.len();
        let j = jacobian(assembly, &parts, &free, &r);
        // The smallest move that reduces every residual: x = Jᵀ (J Jᵀ + λ)⁻¹ (−r).
        let mut jjt = vec![0.0; m * m];
        for a in 0..m {
            for b in 0..m {
                jjt[a * m + b] = (0..n).map(|k| j[a * n + k] * j[b * n + k]).sum::<f64>() + if a == b { damping } else { 0.0 };
            }
        }
        let mut y: Vec<f64> = r.iter().map(|v| -v).collect();
        if !solve_square(&mut jjt, &mut y, m) {
            damping *= 10.0;
            continue;
        }
        let mut x: Vec<f64> = (0..n).map(|k| (0..m).map(|a| j[a * n + k] * y[a]).sum()).collect();
        // No more than about a quarter turn, or a comparable shift, in one go.
        let biggest = x.iter().fold(0.0f64, |a, v| a.max(v.abs()));
        if biggest > ARM {
            x.iter_mut().for_each(|v| *v *= ARM / biggest);
        }
        let tried = nudged(&parts, &free, &x);
        let after = all_residuals(assembly, &tried);
        if norm(&after) < norm(&r) {
            parts = tried;
            r = after;
            damping = (damping / 4.0).max(1e-9);
        } else {
            damping *= 10.0;
            if damping > 1e9 {
                break;
            }
        }
    }

    // Which mates are still off, each judged on its own.
    let mut unmet = vec![];
    for mate in &assembly.mates {
        if let (Some(a), Some(b)) = (parts.get(mate.a.part), parts.get(mate.b.part)) {
            if let Ok(left) = residual(&mate.kind, world(a, &mate.a.place), world(b, &mate.b.place)) {
                let off = norm(&left);
                if off > 1e-5 {
                    unmet.push((mate.id.clone(), (off * 1e6).round() / 1e6));
                }
            }
        }
    }
    let freedom = if n == 0 {
        0
    } else if r.is_empty() {
        n
    } else {
        let mut j = jacobian(assembly, &parts, &free, &r);
        n - rank(&mut j, r.len(), n)
    };
    assembly.parts = parts;
    Report { solved: unmet.is_empty() && invalid.is_empty(), freedom, unmet, invalid }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(id: &str, fixed: bool, position: V3) -> Instance {
        Instance { id: id.into(), file: format!("{id}.sprocky.json"), fixed, position, rotation: upright() }
    }
    fn mate(id: &str, kind: MateKind, a: (usize, Place), b: (usize, Place)) -> Mate {
        Mate { id: id.into(), kind, a: Anchor { part: a.0, place: a.1 }, b: Anchor { part: b.0, place: b.1 } }
    }
    fn close(a: V3, b: V3) -> bool {
        (0..3).all(|k| (a[k] - b[k]).abs() < 1e-6)
    }
    const X: V3 = [1.0, 0.0, 0.0];
    const Y: V3 = [0.0, 1.0, 0.0];
    const Z: V3 = [0.0, 0.0, 1.0];

    /// A plate with a hole, and a pin to go in it: the classic three mates.
    #[test]
    fn a_pin_is_seated_in_a_hole() {
        // The plate: top face at z = 10, hole axis along z through (20, 15).
        // The pin: its axis along its own x, its shoulder a face at x = 0 looking along -x.
        let mut assembly = Assembly {
            parts: vec![part("plate", true, [0.0; 3]), part("pin", false, [80.0, -30.0, 40.0])],
            mates: vec![
                mate("in the hole", MateKind::Concentric, (0, Place::Axis { at: [20.0, 15.0, 0.0], direction: Z }), (1, Place::Axis { at: [0.0; 3], direction: X })),
                mate("shoulder down", MateKind::Coincident { flip: false }, (0, Place::Plane { at: [0.0, 0.0, 10.0], normal: Z }), (1, Place::Plane { at: [0.0; 3], normal: [-1.0, 0.0, 0.0] })),
            ],
        };
        let report = solve(&mut assembly);
        assert!(report.solved, "{report:?}");
        assert_eq!(report.freedom, 1, "the pin can still spin in its hole");
        let pin = &assembly.parts[1];
        // Its axis now points up the hole, and its shoulder sits on the top face over the hole.
        assert!(close(pin.direction(X), Z), "{:?}", pin.direction(X));
        assert!(close(pin.point([0.0; 3]), [20.0, 15.0, 10.0]), "{:?}", pin.point([0.0; 3]));
        assert_eq!(assembly.parts[0].position, [0.0; 3], "the fixed part has not moved");

        // Stop it spinning: a flat on the pin kept parallel to the plate's side.
        assembly.mates.push(mate("no spin", MateKind::Parallel, (0, Place::Plane { at: [0.0; 3], normal: Y }), (1, Place::Plane { at: [0.0, 5.0, 0.0], normal: Y })));
        let report = solve(&mut assembly);
        assert!(report.solved && report.freedom == 0, "{report:?}");
    }

    #[test]
    fn points_edges_and_distances() {
        // A block hung from a corner: point to point leaves it free to turn every way.
        let mut assembly = Assembly { parts: vec![part("a", true, [0.0; 3]), part("b", false, [5.0, 5.0, 5.0])], mates: vec![mate("corner", MateKind::Coincident { flip: false }, (0, Place::Point { at: [10.0, 0.0, 0.0] }), (1, Place::Point { at: [0.0, 0.0, 2.0] }))] };
        let report = solve(&mut assembly);
        assert!(report.solved && report.freedom == 3, "{report:?}");
        assert!(close(assembly.parts[1].point([0.0, 0.0, 2.0]), [10.0, 0.0, 0.0]));

        // Edge on edge, then a point 25 mm from a face: it can still turn about the edge... but not slide.
        let mut assembly = Assembly {
            parts: vec![part("a", true, [0.0; 3]), part("b", false, [3.0, -7.0, 11.0])],
            mates: vec![
                mate("edge on edge", MateKind::Coincident { flip: false }, (0, Place::Axis { at: [0.0; 3], direction: X }), (1, Place::Axis { at: [0.0, 4.0, 0.0], direction: Y })),
                mate("along", MateKind::Distance { value: 25.0 }, (0, Place::Plane { at: [0.0; 3], normal: X }), (1, Place::Point { at: [0.0, 4.0, 0.0] })),
            ],
        };
        let report = solve(&mut assembly);
        assert!(report.solved && report.freedom == 1, "{report:?}");
        let b = &assembly.parts[1];
        assert!(close(b.point([0.0, 4.0, 0.0]), [25.0, 0.0, 0.0]) && close(cross(b.direction(Y), X), [0.0; 3]));

        // Two faces held 12 apart and a 30 degree angle between two edges.
        let mut assembly = Assembly {
            parts: vec![part("a", true, [0.0; 3]), part("b", false, [0.0, 0.0, 40.0])],
            mates: vec![
                mate("gap", MateKind::Distance { value: 12.0 }, (0, Place::Plane { at: [0.0, 0.0, 10.0], normal: Z }), (1, Place::Plane { at: [0.0; 3], normal: [0.0, 0.0, -1.0] })),
                mate("turned", MateKind::Angle { value: 30.0 }, (0, Place::Axis { at: [0.0; 3], direction: X }), (1, Place::Axis { at: [0.0; 3], direction: X })),
            ],
        };
        let report = solve(&mut assembly);
        assert!(report.solved, "{report:?}");
        let b = &assembly.parts[1];
        assert!((b.point([0.0; 3])[2] - 22.0).abs() < 1e-6 && (dot(b.direction(X), X) - 30f64.to_radians().cos()).abs() < 1e-6);
    }

    #[test]
    fn what_cannot_be_is_reported_not_forced() {
        // The same two faces asked to be both touching and 5 apart.
        let touching = (0, Place::Plane { at: [0.0; 3], normal: Z });
        let other = (1, Place::Plane { at: [0.0; 3], normal: [0.0, 0.0, -1.0] });
        let mut assembly = Assembly { parts: vec![part("a", true, [0.0; 3]), part("b", false, [0.0, 0.0, 9.0])], mates: vec![mate("touch", MateKind::Coincident { flip: false }, touching, other), mate("apart", MateKind::Distance { value: 5.0 }, touching, other)] };
        let report = solve(&mut assembly);
        assert!(!report.solved && !report.unmet.is_empty(), "{report:?}");

        // A mate that makes no sense for its places, and one naming a part that is not there.
        let mut assembly = Assembly {
            parts: vec![part("a", true, [0.0; 3]), part("b", false, [0.0; 3])],
            mates: vec![mate("odd", MateKind::Concentric, (0, Place::Point { at: [0.0; 3] }), (1, Place::Point { at: [0.0; 3] })), mate("lost", MateKind::Parallel, (0, Place::Axis { at: [0.0; 3], direction: X }), (7, Place::Axis { at: [0.0; 3], direction: X }))],
        };
        let report = solve(&mut assembly);
        assert!(!report.solved);
        assert_eq!(report.invalid.iter().map(|i| i.0.as_str()).collect::<Vec<_>>(), ["odd", "lost"]);

        // The file format round-trips, and reads the way the docs show it.
        let text = r#"{"parts":[{"id":"plate","file":"plate.sprocky.json","fixed":true},{"id":"pin","file":"pin.sprocky.json","position":[0,0,30]}],
          "mates":[{"id":"m1","type":"concentric","a":{"part":0,"place":{"type":"axis","at":[20,15,0],"direction":[0,0,1]}},"b":{"part":1,"place":{"type":"axis","at":[0,0,0],"direction":[0,0,1]}}},
                   {"id":"m2","type":"coincident","flip":true,"a":{"part":0,"place":{"type":"plane","at":[0,0,10],"normal":[0,0,1]}},"b":{"part":1,"place":{"type":"plane","at":[0,0,0],"normal":[0,0,1]}}}]}"#;
        let mut read: Assembly = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::from_str::<Assembly>(&serde_json::to_string(&read).unwrap()).unwrap(), read);
        let report = solve(&mut read);
        assert!(report.solved && report.freedom == 1 && close(read.parts[1].position, [20.0, 15.0, 10.0]), "{report:?} {:?}", read.parts[1]);
    }
}
