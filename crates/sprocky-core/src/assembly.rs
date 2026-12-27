//! Assemblies: parts placed in space and held together by mates.
//!
//! An assembly lists its parts (each a part file, with a position and
//! orientation) and the mates between them. A mate ties a place on one part to
//! a place on another: a point, an axis (a straight edge or the centre line of
//! a hole or shaft) or a plane (a flat face). [`solve`] moves the parts that
//! are not fixed, as little as it can, until every mate holds, and says how
//! much freedom is left.
//!
//! A mechanism moves by a [`Drive`]: one part turned about an axis or slid
//! along it. [`advance`] moves it a little at a time and lets every other part
//! follow by its mates. Gears and screws, whose parts move each other by
//! touching, are mates too ([`MateKind::Gear`], [`MateKind::Screw`]): they say
//! how much one part turns or slides for a turn of the other.

use serde::{Deserialize, Serialize};

pub type V3 = [f64; 3];
/// A rotation as a unit quaternion `[w, x, y, z]`.
pub type Quat = [f64; 4];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Assembly {
    #[serde(default)]
    pub parts: Vec<Instance>,
    #[serde(default)]
    pub mates: Vec<Mate>,
    /// How the mechanism is set in motion, if it is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drive: Option<Drive>,
    /// Where parts were moved to by hand in the exploded view: for each part, how much further it goes when
    /// fully apart, on top of where the mates send it. Empty, or one entry per part.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub explode: Vec<V3>,
}

/// What sets a mechanism in motion: one part turned about an axis, or slid along it.
/// The parts as saved are where the motion starts (0).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Drive {
    /// The part that is moved.
    pub part: usize,
    /// The axis, in the part's own coordinates: a point on it and its direction.
    pub at: V3,
    pub direction: V3,
    /// Slid along the axis (mm) instead of turned about it (degrees).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub slide: bool,
    /// Where the motion runs from and to, in degrees or mm from where the parts were saved.
    #[serde(default)]
    pub from: f64,
    #[serde(default = "full_turn")]
    pub to: f64,
}

fn full_turn() -> f64 {
    360.0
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
    /// Two parts that turn each other, as meshed gears, a belt or a chain do: for each turn of `a` about its
    /// axis, `b` makes `ratio` turns about its own. Negative when they turn opposite ways, as two gears in
    /// mesh do. It holds while the mechanism moves; it does not place the parts.
    Gear { ratio: f64 },
    /// A screw and its nut, or a pinion and its rack: for each turn of `a` about its axis (relative to `b`),
    /// `b` slides `lead` mm along its own axis.
    Screw { lead: f64 },
}

impl MateKind {
    /// Holds only while the mechanism moves: a gear or a screw.
    pub fn is_coupling(&self) -> bool {
        matches!(self, MateKind::Gear { .. } | MateKind::Screw { .. })
    }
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
        // Gears and screws say how parts move together, not where they sit.
        (MateKind::Gear { .. } | MateKind::Screw { .. }, Axis(..), Axis(..)) => vec![],
        (MateKind::Gear { .. }, _, _) => return Err("a gear joins the two axes the parts turn about".into()),
        (MateKind::Screw { .. }, _, _) => return Err("a screw joins the axis one part turns about and the axis the other slides along".into()),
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

/// One small move of a mechanism: where the parts were, and how far the driven part is to go from there.
struct Step<'a> {
    from: &'a [Instance],
    drive: Option<(&'a Drive, f64)>,
}

fn conjugate(q: Quat) -> Quat {
    [q[0], -q[1], -q[2], -q[3]]
}

/// How far a part has turned about a direction since `was`, in radians.
fn twist(now: &Instance, was: &Instance, about: V3) -> f64 {
    let q = quat_mul(now.rotation, conjugate(was.rotation));
    let mut angle = 2.0 * dot([q[1], q[2], q[3]], about).atan2(q[0]);
    if angle > std::f64::consts::PI {
        angle -= std::f64::consts::TAU;
    } else if angle < -std::f64::consts::PI {
        angle += std::f64::consts::TAU;
    }
    angle
}

fn axis_of(place: &Place) -> Option<(V3, V3)> {
    match place {
        Place::Axis { at, direction } => Some((*at, *direction)),
        _ => None,
    }
}

fn all_residuals(assembly: &Assembly, parts: &[Instance], step: Option<&Step>) -> Vec<f64> {
    let mut all: Vec<f64> = assembly.mates.iter().flat_map(|m| match (parts.get(m.a.part), parts.get(m.b.part)) {
        (Some(a), Some(b)) => residual(&m.kind, world(a, &m.a.place), world(b, &m.b.place)).unwrap_or_default(),
        _ => vec![],
    }).collect();
    let Some(step) = step else { return all };
    // What moving adds: gears and screws carry motion across, and the driven part goes where it is sent.
    for mate in assembly.mates.iter().filter(|m| m.kind.is_coupling()) {
        let (Some(a), Some(b), Some(was_a), Some(was_b)) = (parts.get(mate.a.part), parts.get(mate.b.part), step.from.get(mate.a.part), step.from.get(mate.b.part)) else { continue };
        let (Some((at_a, dir_a)), Some((at_b, dir_b))) = (axis_of(&mate.a.place), axis_of(&mate.b.place)) else { continue };
        let (da, db) = (unit(was_a.direction(dir_a)), unit(was_b.direction(dir_b)));
        match mate.kind {
            MateKind::Gear { ratio } => all.push((twist(b, was_b, db) - ratio * twist(a, was_a, da)) * ARM),
            MateKind::Screw { lead } => {
                let turned = twist(a, was_a, da) - twist(b, was_b, da);
                let slid = dot(sub(sub(b.point(at_b), was_b.point(at_b)), sub(a.point(at_a), was_a.point(at_a))), db);
                all.push(slid - lead * turned / std::f64::consts::TAU);
            }
            _ => {}
        }
    }
    if let Some((drive, amount)) = step.drive {
        if let (Some(now), Some(was)) = (parts.get(drive.part), step.from.get(drive.part)) {
            let (at, d) = (was.point(drive.at), unit(was.direction(drive.direction)));
            if drive.slide {
                all.push(dot(sub(now.point(drive.at), at), d) - amount);
                // Slid, not turned.
                all.push(twist(now, was, d) * ARM);
            } else {
                all.push((twist(now, was, d) - amount.to_radians()) * ARM);
                // About this axis, not one beside it.
                all.extend(off_line(now.point(drive.at), at, d));
            }
        }
    }
    all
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

fn jacobian(assembly: &Assembly, parts: &[Instance], free: &[usize], base: &[f64], step: Option<&Step>) -> Vec<f64> {
    let (m, n) = (base.len(), free.len() * 6);
    let mut j = vec![0.0; m * n];
    let small = 1e-6;
    let mut x = vec![0.0; n];
    for col in 0..n {
        x[col] = small;
        let moved = all_residuals(assembly, &nudged(parts, free, &x), step);
        x[col] = 0.0;
        for row in 0..m {
            j[row * n + col] = (moved[row] - base[row]) / small;
        }
    }
    j
}

fn norm(r: &[f64]) -> f64 {
    r.iter().map(|v| v * v).sum::<f64>().sqrt()
}

/// The parts that may be moved. With no part fixed, the first is treated as fixed.
fn free_parts(assembly: &Assembly) -> Vec<usize> {
    let anchored = assembly.parts.iter().any(|p| p.fixed);
    assembly.parts.iter().enumerate().filter(|(i, p)| !(p.fixed || (!anchored && *i == 0))).map(|(i, _)| i).collect()
}

/// Move the free parts, as little as possible, until everything asked of them holds. Returns where they end up and what is left over.
fn settle(assembly: &Assembly, mut parts: Vec<Instance>, free: &[usize], step: Option<&Step>) -> (Vec<Instance>, Vec<f64>) {
    let n = free.len() * 6;
    let mut damping = 1e-6;
    let mut r = all_residuals(assembly, &parts, step);
    for _ in 0..200 {
        if norm(&r) < 1e-9 || n == 0 || r.is_empty() {
            break;
        }
        let m = r.len();
        let j = jacobian(assembly, &parts, free, &r, step);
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
        let tried = nudged(&parts, free, &x);
        let after = all_residuals(assembly, &tried, step);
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
    (parts, r)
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
    let free = free_parts(assembly);
    let n = free.len() * 6;
    let (parts, _) = settle(assembly, assembly.parts.clone(), &free, None);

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
    // The ways left to move, counting a gear or a screw as tying two of them into one.
    let still = Step { from: &parts, drive: None };
    let r = all_residuals(assembly, &parts, Some(&still));
    let freedom = if n == 0 {
        0
    } else if r.is_empty() {
        n
    } else {
        let mut j = jacobian(assembly, &parts, &free, &r, Some(&still));
        n - rank(&mut j, r.len(), n)
    };
    assembly.parts = parts;
    Report { solved: unmet.is_empty() && invalid.is_empty(), freedom, unmet, invalid }
}

/// How a move went.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Moved {
    /// How far the driven part got, in degrees or mm: all of what was asked unless something stopped it.
    pub reached: f64,
    /// Why it stopped short, if it did.
    pub blocked: Option<String>,
}

/// Move the driven part on by `amount` (degrees, or mm for a slide) from where the parts are now, and let
/// the others follow by their mates. It goes a little at a time, so that parts swing round the way real
/// ones would; if the mechanism binds, it stops at the last place everything still held.
pub fn advance(assembly: &mut Assembly, drive: &Drive, amount: f64) -> Moved {
    let Some(driven) = assembly.parts.get(drive.part).map(|p| p.id.clone()) else { return Moved { reached: 0.0, blocked: Some("the driven part is not in the assembly".into()) } };
    let free = free_parts(assembly);
    if !free.contains(&drive.part) {
        return Moved { reached: 0.0, blocked: Some(format!("{driven} is fixed: fix another part instead, or drive one that can move")) };
    }
    // Small enough steps that the fastest gear turns well under half a turn in one.
    let fastest = assembly.mates.iter().filter_map(|m| if let MateKind::Gear { ratio } = m.kind { Some(ratio.abs()) } else { None }).fold(1.0, f64::max);
    let steps = ((amount.abs() * fastest / 5.0).ceil() as usize).max(1);
    let each = amount / steps as f64;
    for done in 0..steps {
        let from = assembly.parts.clone();
        let step = Step { from: &from, drive: Some((drive, each)) };
        let (parts, left) = settle(assembly, from.clone(), &free, Some(&step));
        if norm(&left) > 1e-5 {
            // Say which mate gave out, where one did; otherwise it is the drive itself that cannot be followed.
            let worst = assembly.mates.iter().filter(|m| !m.kind.is_coupling()).filter_map(|m| {
                let off = norm(&residual(&m.kind, world(parts.get(m.a.part)?, &m.a.place), world(parts.get(m.b.part)?, &m.b.place)).ok()?);
                (off > 1e-6).then_some((off, m.id.as_str()))
            }).max_by(|a, b| a.0.total_cmp(&b.0));
            let how = if drive.slide { "slide along" } else { "turn about" };
            let why = match worst {
                Some((_, mate)) => format!("{driven} cannot {how} that axis any further: the mate “{mate}” would no longer hold"),
                None => format!("{driven} cannot {how} that axis: its mates hold it"),
            };
            return Moved { reached: each * done as f64, blocked: Some(why) };
        }
        assembly.parts = parts;
    }
    Moved { reached: amount, blocked: None }
}

/// Pull a part by a point on it (`grab`, in the part's own coordinates) towards `target`, as far as its mates
/// allow, and let whatever is mated to it follow. A part held on a pin swings round it; one in a slot slides;
/// gears turn each other. Returns whether anything moved.
pub fn drag(assembly: &mut Assembly, part: usize, grab: V3, target: V3) -> bool {
    let free = free_parts(assembly);
    if !free.contains(&part) {
        return false;
    }
    let n = free.len() * 6;
    let start = assembly.parts.clone();
    let step = Step { from: &start, drive: None };
    let mut moved = false;
    for _ in 0..6 {
        let parts = assembly.parts.clone();
        let held = parts[part].point(grab);
        let want = sub(target, held);
        if dot(want, want).sqrt() < 1e-6 {
            break;
        }
        // How the grabbed point moves with each way the free parts can be nudged.
        let small = 1e-6;
        let mut x = vec![0.0; n];
        let mut pull = vec![0.0; 3 * n];
        for col in 0..n {
            x[col] = small;
            let at = nudged(&parts, &free, &x)[part].point(grab);
            for k in 0..3 {
                pull[k * n + col] = (at[k] - held[k]) / small;
            }
            x[col] = 0.0;
        }
        // Take out of each of those the part the mates forbid: what is left moves the point without breaking a mate.
        let r = all_residuals(assembly, &parts, Some(&step));
        let m = r.len();
        if m > 0 {
            let j = jacobian(assembly, &parts, &free, &r, Some(&step));
            for k in 0..3 {
                let row: Vec<f64> = pull[k * n..(k + 1) * n].to_vec();
                let mut jjt = vec![0.0; m * m];
                for a in 0..m {
                    for b in 0..m {
                        jjt[a * m + b] = (0..n).map(|c| j[a * n + c] * j[b * n + c]).sum::<f64>() + if a == b { 1e-9 } else { 0.0 };
                    }
                }
                let mut y: Vec<f64> = (0..m).map(|a| (0..n).map(|c| j[a * n + c] * row[c]).sum()).collect();
                if !solve_square(&mut jjt, &mut y, m) {
                    return moved;
                }
                for c in 0..n {
                    pull[k * n + c] = row[c] - (0..m).map(|a| j[a * n + c] * y[a]).sum::<f64>();
                }
            }
        }
        // The smallest allowed move that takes the point where it is wanted, or as near as it can go.
        let mut aat = [0.0; 9];
        for a in 0..3 {
            for b in 0..3 {
                aat[a * 3 + b] = (0..n).map(|c| pull[a * n + c] * pull[b * n + c]).sum::<f64>() + if a == b { 1e-4 } else { 0.0 };
            }
        }
        let mut y = want.to_vec();
        if !solve_square(&mut aat, &mut y, 3) {
            break;
        }
        let mut x: Vec<f64> = (0..n).map(|c| (0..3).map(|k| pull[k * n + c] * y[k]).sum()).collect();
        // Swing round a little at a time: a straight step along a curve drifts off it.
        let turn = x.chunks(6).fold(0.0f64, |a, s| a.max(s[3].abs()).max(s[4].abs()).max(s[5].abs()));
        if turn > ARM * 0.15 {
            x.iter_mut().for_each(|v| *v *= ARM * 0.15 / turn);
        }
        if x.iter().all(|v| v.abs() < 1e-9) {
            break;
        }
        // Tidy what a straight step leaves over, so the mates hold exactly; if they cannot, stay put.
        let (settled, left) = settle(assembly, nudged(&parts, &free, &x), &free, Some(&step));
        if norm(&left) > 1e-5 {
            break;
        }
        assembly.parts = settled;
        moved = true;
    }
    moved
}

/// How far each part moves when the assembly is pulled apart to show how it goes together: 0 is assembled,
/// 1 fully apart. Each part leaves the one it is mated to along the mate between them (out of a hole, off
/// a face), and parts further down the chain go further. `boxes` are the parts' extents in their own coordinates.
pub fn exploded(assembly: &Assembly, boxes: &[(V3, V3)], amount: f64) -> Vec<V3> {
    let count = assembly.parts.len();
    let mut offset = vec![[0.0; 3]; count];
    if count == 0 || amount == 0.0 {
        return offset;
    }
    // What was set by hand comes on top, and whatever is mated to a part moved by hand goes with it.
    let by_hand = |i: usize| scale(assembly.explode.get(i).copied().unwrap_or([0.0; 3]), amount);
    let corners = |i: usize| -> Vec<V3> {
        let (low, high) = boxes.get(i).copied().unwrap_or(([-10.0; 3], [10.0; 3]));
        (0..8).map(|k| assembly.parts[i].point([if k & 1 == 0 { low[0] } else { high[0] }, if k & 2 == 0 { low[1] } else { high[1] }, if k & 4 == 0 { low[2] } else { high[2] }])).collect()
    };
    let middle = |i: usize| scale(corners(i).iter().fold([0.0; 3], |sum, c| add(sum, *c)), 1.0 / 8.0);
    // Half of how far a part reaches along a direction.
    let reach = |i: usize, d: V3| {
        let along: Vec<f64> = corners(i).iter().map(|c| dot(*c, d)).collect();
        (along.iter().fold(f64::MIN, |a, v| a.max(*v)) - along.iter().fold(f64::MAX, |a, v| a.min(*v))) / 2.0
    };
    let anchored = assembly.parts.iter().any(|p| p.fixed);
    let mut placed: Vec<bool> = assembly.parts.iter().enumerate().map(|(i, p)| p.fixed || (!anchored && i == 0)).collect();
    for i in (0..count).filter(|i| placed[*i]) {
        offset[i] = by_hand(i);
    }
    let mut depth = vec![0usize; count];
    let overall = scale((0..count).fold([0.0; 3], |sum, i| add(sum, middle(i))), 1.0 / count as f64);
    // The way a part leaves the one it is mated to, and how telling the mate is: a part seated on a face lifts
    // off it (1); one on a shared axis draws out along it (2); any other mate only hints at a direction (3).
    let leaving = |m: &Mate, parent: usize, child: usize, offset: &[V3]| -> Option<(u8, V3)> {
        let (on_parent, on_child) = if m.a.part == parent { (m.a, m.b) } else { (m.b, m.a) };
        let seats = matches!(m.kind, MateKind::Coincident { flip: false } | MateKind::Distance { .. });
        if let (true, Place::Plane { normal, .. }, Place::Plane { .. }) = (seats, on_parent.place, on_child.place) {
            return Some((1, unit(assembly.parts[parent].direction(normal))));
        }
        let (rank, d) = match (m.kind, on_parent.place, on_child.place) {
            (MateKind::Concentric | MateKind::Coincident { .. }, Place::Axis { direction, .. }, Place::Axis { .. }) => (2, unit(assembly.parts[parent].direction(direction))),
            (_, Place::Axis { direction, .. }, _) => (3, unit(assembly.parts[parent].direction(direction))),
            (_, _, Place::Axis { direction, .. }) => (3, unit(assembly.parts[child].direction(direction))),
            (_, Place::Plane { normal, .. }, _) => (3, unit(assembly.parts[parent].direction(normal))),
            _ => return None,
        };
        // A stack keeps going the way it has been coming apart; otherwise, to the side the part is on.
        let going = dot(offset[parent], d);
        let lean = if going.abs() > 1e-9 { going } else { dot(sub(middle(child), middle(parent)), d) };
        Some((rank, if lean < -1e-6 { scale(d, -1.0) } else { d }))
    };
    loop {
        // Of every part that could be placed next, take the one with the most telling mate, nearest the fixed part.
        let mut best: Option<((u8, usize), usize, usize, V3)> = None;
        for m in assembly.mates.iter().filter(|m| !m.kind.is_coupling()) {
            for (parent, child) in [(m.a.part, m.b.part), (m.b.part, m.a.part)] {
                if parent >= count || child >= count || !placed[parent] || placed[child] {
                    continue;
                }
                let (rank, way) = leaving(m, parent, child, &offset).unwrap_or((4, unit(sub(middle(child), middle(parent)))));
                if best.as_ref().is_none_or(|b| (rank, depth[parent]) < b.0) {
                    best = Some(((rank, depth[parent]), parent, child, way));
                }
            }
        }
        if let Some((_, parent, child, way)) = best {
            offset[child] = add(add(offset[parent], scale(way, amount * 1.5 * (reach(parent, way) + reach(child, way)))), by_hand(child));
            depth[child] = depth[parent] + 1;
            placed[child] = true;
            continue;
        }
        // Parts mated to nothing reached so far move straight out from the middle, and anything mated to them follows.
        let Some(loose) = (0..count).find(|i| !placed[*i]) else { break };
        let way = unit(sub(middle(loose), overall));
        offset[loose] = add(scale(way, amount * 1.5 * reach(loose, way)), by_hand(loose));
        placed[loose] = true;
    }
    offset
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
            drive: None,
            explode: vec![],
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
        let mut assembly = Assembly { drive: None, explode: vec![], parts: vec![part("a", true, [0.0; 3]), part("b", false, [5.0, 5.0, 5.0])], mates: vec![mate("corner", MateKind::Coincident { flip: false }, (0, Place::Point { at: [10.0, 0.0, 0.0] }), (1, Place::Point { at: [0.0, 0.0, 2.0] }))] };
        let report = solve(&mut assembly);
        assert!(report.solved && report.freedom == 3, "{report:?}");
        assert!(close(assembly.parts[1].point([0.0, 0.0, 2.0]), [10.0, 0.0, 0.0]));

        // Edge on edge, then a point 25 mm from a face: it can still turn about the edge... but not slide.
        let mut assembly = Assembly {
            drive: None,
            explode: vec![],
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
            drive: None,
            explode: vec![],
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
        let mut assembly = Assembly { drive: None, explode: vec![], parts: vec![part("a", true, [0.0; 3]), part("b", false, [0.0, 0.0, 9.0])], mates: vec![mate("touch", MateKind::Coincident { flip: false }, touching, other), mate("apart", MateKind::Distance { value: 5.0 }, touching, other)] };
        let report = solve(&mut assembly);
        assert!(!report.solved && !report.unmet.is_empty(), "{report:?}");

        // A mate that makes no sense for its places, and one naming a part that is not there.
        let mut assembly = Assembly {
            drive: None,
            explode: vec![],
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

    fn axis(at: V3, direction: V3) -> Place {
        Place::Axis { at, direction }
    }
    fn plane(at: V3, normal: V3) -> Place {
        Place::Plane { at, normal }
    }
    /// A part that turns on a pin of the base at `at`, about z, sitting on the base's top face (z = 0).
    fn hinged(assembly: &mut Assembly, name: &str, at: V3) -> usize {
        let index = assembly.parts.len();
        assembly.parts.push(part(name, false, at));
        assembly.mates.push(mate(&format!("{name} on its pin"), MateKind::Concentric, (0, axis(at, Z)), (index, axis([0.0; 3], Z))));
        assembly.mates.push(mate(&format!("{name} seated"), MateKind::Coincident { flip: false }, (0, plane([0.0; 3], Z)), (index, plane([0.0; 3], [0.0, 0.0, -1.0]))));
        index
    }
    fn turn_of(part: usize) -> Drive {
        Drive { part, at: [0.0; 3], direction: Z, slide: false, from: 0.0, to: 360.0 }
    }

    #[test]
    fn gears_turn_each_other() {
        let mut assembly = Assembly { parts: vec![part("base", true, [0.0; 3])], ..Default::default() };
        let (small, large) = (hinged(&mut assembly, "small", [0.0; 3]), hinged(&mut assembly, "large", [30.0, 0.0, 0.0]));
        assert_eq!(solve(&mut assembly).freedom, 2, "each spins on its own");
        // 12 teeth driving 24: the large one makes half a turn the other way for each turn of the small.
        assembly.mates.push(mate("mesh", MateKind::Gear { ratio: -0.5 }, (small, axis([0.0; 3], Z)), (large, axis([0.0; 3], Z))));
        let report = solve(&mut assembly);
        assert!(report.solved && report.freedom == 1, "in mesh they move as one: {report:?}");

        let moved = advance(&mut assembly, &turn_of(small), 90.0);
        assert_eq!(moved, Moved { reached: 90.0, blocked: None });
        assert!(close(assembly.parts[small].direction(X), Y), "{:?}", assembly.parts[small].direction(X));
        let d = assembly.parts[large].direction(X);
        assert!((d[0] - 45f64.to_radians().cos()).abs() < 1e-6 && (d[1] + 45f64.to_radians().sin()).abs() < 1e-6, "45° back: {d:?}");
        assert!(close(assembly.parts[large].position, [30.0, 0.0, 0.0]), "it stays on its pin");
        // Either end can be the one that is driven; many turns add up without drifting.
        advance(&mut assembly, &turn_of(large), -45.0 - 360.0 * 3.0);
        let d = assembly.parts[small].direction(X);
        assert!((d[0] + 1.0).abs() < 1e-6 && d[1].abs() < 1e-6, "the small one has gone on to 180° (90 + 90 + six whole turns): {d:?}");
        assert!(solve(&mut assembly).solved);
    }

    #[test]
    fn a_part_is_dragged_as_far_as_its_mates_allow() {
        // A loose part goes where it is pulled.
        let mut assembly = Assembly { parts: vec![part("base", true, [0.0; 3]), part("loose", false, [50.0, 0.0, 0.0])], ..Default::default() };
        assert!(drag(&mut assembly, 1, [0.0; 3], [60.0, 5.0, -3.0]));
        assert!(close(assembly.parts[1].position, [60.0, 5.0, -3.0]), "{:?}", assembly.parts[1].position);
        assert!(close(assembly.parts[1].direction(X), X), "pulled by its middle, it does not turn");
        // The fixed part does not move.
        assert!(!drag(&mut assembly, 0, [0.0; 3], [5.0, 0.0, 0.0]) && close(assembly.parts[0].position, [0.0; 3]));

        // An arm on a pin, pulled by its tip, swings round the pin and stays on it.
        let mut assembly = Assembly { parts: vec![part("base", true, [0.0; 3])], ..Default::default() };
        let arm = hinged(&mut assembly, "arm", [0.0; 3]);
        solve(&mut assembly);
        let tip = [40.0, 0.0, 0.0];
        assert!(drag(&mut assembly, arm, tip, [0.0, 40.0, 0.0]));
        assert!(close(assembly.parts[arm].position, [0.0; 3]), "{:?}", assembly.parts[arm].position);
        let now = assembly.parts[arm].point(tip);
        assert!((now[0].powi(2) + now[1].powi(2)).sqrt() > 39.99 && now[1] > 20.0 && now[2].abs() < 1e-6, "the tip went round towards where it was pulled: {now:?}");
        // Pulled straight away from the pin it cannot follow, and the mates still hold.
        let before = assembly.parts[arm].point(tip);
        drag(&mut assembly, arm, tip, scale(before, 2.0));
        assert!(close(assembly.parts[arm].point(tip), before));
        assert!(solve(&mut assembly).solved);

        // In mesh, dragging one gear turns the other.
        let mut assembly = Assembly { parts: vec![part("base", true, [0.0; 3])], ..Default::default() };
        let (small, large) = (hinged(&mut assembly, "small", [0.0; 3]), hinged(&mut assembly, "large", [30.0, 0.0, 0.0]));
        assembly.mates.push(mate("mesh", MateKind::Gear { ratio: -0.5 }, (small, axis([0.0; 3], Z)), (large, axis([0.0; 3], Z))));
        solve(&mut assembly);
        for k in 1..=9 {
            let a = (k as f64 * 10.0).to_radians();
            drag(&mut assembly, small, [10.0, 0.0, 0.0], [10.0 * a.cos(), 10.0 * a.sin(), 0.0]);
        }
        assert!(close(assembly.parts[small].direction(X), Y), "{:?}", assembly.parts[small].direction(X));
        let d = assembly.parts[large].direction(X);
        assert!((d[0] - 45f64.to_radians().cos()).abs() < 1e-4 && (d[1] + 45f64.to_radians().sin()).abs() < 1e-4, "{d:?}");
    }

    #[test]
    fn a_cycloidal_disc_orbits_and_creeps_backwards() {
        // An input shaft with an eccentric 2 mm off its centre; a ten-lobed disc rides on the eccentric.
        let mut assembly = Assembly { parts: vec![part("housing", true, [0.0; 3])], ..Default::default() };
        let shaft = hinged(&mut assembly, "shaft", [0.0; 3]);
        assembly.parts.push(part("disc", false, [2.0, 0.0, 3.0]));
        let disc = 2;
        assembly.mates.extend([
            mate("disc on the eccentric", MateKind::Concentric, (shaft, axis([2.0, 0.0, 0.0], Z)), (disc, axis([0.0; 3], Z))),
            mate("disc level", MateKind::Coincident { flip: true }, (0, plane([0.0, 0.0, 3.0], Z)), (disc, plane([0.0; 3], Z))),
            // The ring pins turn it back one lobe for each turn of the shaft.
            mate("lobes on ring pins", MateKind::Gear { ratio: -0.1 }, (shaft, axis([0.0; 3], Z)), (disc, axis([0.0; 3], Z))),
        ]);
        let report = solve(&mut assembly);
        assert!(report.solved && report.freedom == 1, "{report:?}");
        let turned = |a: &Assembly| {
            let d = a.parts[disc].direction(X);
            d[1].atan2(d[0]).to_degrees()
        };
        // Half a turn in: the disc's centre has swung to the other side, and it has turned 18° the other way.
        advance(&mut assembly, &turn_of(shaft), 180.0);
        assert!(close(assembly.parts[disc].position, [-2.0, 0.0, 3.0]), "{:?}", assembly.parts[disc].position);
        assert!((turned(&assembly) + 18.0).abs() < 1e-5, "{}", turned(&assembly));
        // Ten turns of the shaft bring the disc once round, backwards, to where it began.
        advance(&mut assembly, &turn_of(shaft), 180.0 + 360.0 * 4.0);
        assert!((turned(&assembly).abs() - 180.0).abs() < 1e-4, "five turns in, half way round: {}", turned(&assembly));
        advance(&mut assembly, &turn_of(shaft), 360.0 * 5.0);
        assert!(turned(&assembly).abs() < 1e-4 && close(assembly.parts[disc].position, [2.0, 0.0, 3.0]), "{} {:?}", turned(&assembly), assembly.parts[disc].position);
    }

    #[test]
    fn a_crank_pushes_a_slider() {
        // Crank: turns at the origin, with a pin 10 mm out. Rod: 40 mm between its eyes. Slider: runs along x.
        let mut assembly = Assembly { parts: vec![part("base", true, [0.0; 3])], ..Default::default() };
        let crank = hinged(&mut assembly, "crank", [0.0; 3]);
        assembly.parts.push(part("rod", false, [10.0, 0.0, 5.0]));
        assembly.parts.push(part("slider", false, [50.0, 0.0, 5.0]));
        let (rod, slider) = (2, 3);
        assembly.mates.extend([
            mate("rod on crank pin", MateKind::Concentric, (crank, axis([10.0, 0.0, 0.0], Z)), (rod, axis([0.0; 3], Z))),
            mate("rod on slider pin", MateKind::Concentric, (rod, axis([40.0, 0.0, 0.0], Z)), (slider, axis([0.0; 3], Z))),
            mate("slider in its guide", MateKind::Concentric, (0, axis([0.0, 0.0, 5.0], X)), (slider, axis([0.0; 3], X))),
            mate("rod level", MateKind::Coincident { flip: true }, (0, plane([0.0, 0.0, 5.0], Z)), (rod, plane([0.0; 3], Z))),
        ]);
        let report = solve(&mut assembly);
        assert!(report.solved && report.freedom == 1, "one way to move, the crank's: {report:?}");
        assert!(close(assembly.parts[slider].position, [50.0, 0.0, 5.0]));

        let drive = turn_of(crank);
        // A quarter turn: the pin is at (0, 10), the rod leans, the slider is at sqrt(40² − 10²).
        assert!(advance(&mut assembly, &drive, 90.0).blocked.is_none());
        let at = assembly.parts[slider].position;
        assert!((at[0] - 1500f64.sqrt()).abs() < 1e-5 && at[1].abs() < 1e-6, "{at:?}");
        // Half a turn: pulled right back.
        advance(&mut assembly, &drive, 90.0);
        assert!(close(assembly.parts[slider].position, [30.0, 0.0, 5.0]), "{:?}", assembly.parts[slider].position);
        // And round again to where it began.
        advance(&mut assembly, &drive, 180.0);
        assert!((assembly.parts[slider].position[0] - 50.0).abs() < 1e-5 && close(assembly.parts[rod].direction(X), X));

        // Driven from the other end it binds at the end of its stroke, and says so, stopping where everything still held.
        let push = Drive { part: slider, at: [0.0; 3], direction: X, slide: true, from: 0.0, to: 10.0 };
        let moved = advance(&mut assembly, &push, 10.0);
        assert!(moved.reached < 10.0 && moved.blocked.as_deref().is_some_and(|why| why.contains("slider cannot slide")), "{moved:?}");
        assert!(solve(&mut assembly).solved);
        // A fixed part cannot be driven.
        assert!(advance(&mut assembly, &turn_of(0), 10.0).blocked.unwrap().contains("fixed"));
    }

    #[test]
    fn a_screw_moves_its_nut() {
        let mut assembly = Assembly { parts: vec![part("base", true, [0.0; 3])], ..Default::default() };
        let screw = hinged(&mut assembly, "screw", [0.0; 3]);
        assembly.parts.push(part("nut", false, [0.0, 0.0, 10.0]));
        assembly.mates.extend([
            mate("nut on the screw", MateKind::Concentric, (screw, axis([0.0; 3], Z)), (2, axis([0.0; 3], Z))),
            mate("nut kept from turning", MateKind::Parallel, (0, plane([0.0; 3], X)), (2, plane([0.0; 3], X))),
            mate("thread", MateKind::Screw { lead: 2.0 }, (screw, axis([0.0; 3], Z)), (2, axis([0.0; 3], Z))),
        ]);
        let report = solve(&mut assembly);
        assert!(report.solved && report.freedom == 1, "{report:?}");
        // Three turns of a 2 mm thread.
        assert!(advance(&mut assembly, &turn_of(screw), 1080.0).blocked.is_none());
        assert!(close(assembly.parts[2].position, [0.0, 0.0, 16.0]), "{:?}", assembly.parts[2].position);
        assert!(close(assembly.parts[2].direction(X), X), "the nut has not turned");

        // The drive and the couplings are kept in the file.
        assembly.drive = Some(turn_of(screw));
        let text = serde_json::to_string(&assembly).unwrap();
        assert!(text.contains(r#""type":"screw","lead":2.0"#) && text.contains(r#""drive":{"part":1"#), "{text}");
        let read: Assembly = serde_json::from_str(&text).unwrap();
        assert_eq!((read.drive, &read.mates), (assembly.drive, &assembly.mates));
    }

    #[test]
    fn parts_come_apart_along_their_mates() {
        // A plate (10 thick, top at z = 10), a pin down through a hole in it, and a washer under the pin's head.
        let assembly = Assembly {
            drive: None,
            explode: vec![],
            parts: vec![part("plate", true, [0.0; 3]), part("washer", false, [20.0, 15.0, 10.0]), part("pin", false, [20.0, 15.0, 12.0]), part("spare", false, [200.0, 0.0, 0.0])],
            mates: vec![
                mate("washer on plate", MateKind::Coincident { flip: false }, (0, plane([0.0, 0.0, 10.0], Z)), (1, plane([0.0; 3], [0.0, 0.0, -1.0]))),
                mate("washer round hole", MateKind::Concentric, (0, axis([20.0, 15.0, 0.0], Z)), (1, axis([0.0; 3], Z))),
                mate("pin in washer", MateKind::Concentric, (2, axis([0.0; 3], Z)), (1, axis([0.0; 3], Z))),
            ],
        };
        let boxes = [([0.0, 0.0, 0.0], [60.0, 40.0, 10.0]), ([-8.0, -8.0, 0.0], [8.0, 8.0, 2.0]), ([-3.0, -3.0, -12.0], [3.0, 3.0, 4.0]), ([-5.0; 3], [5.0; 3])];
        assert_eq!(exploded(&assembly, &boxes, 0.0), vec![[0.0; 3]; 4]);
        let apart = exploded(&assembly, &boxes, 1.0);
        assert_eq!(apart[0], [0.0; 3], "the fixed part stays");
        // The washer lifts off the top face; the pin, mated to the washer, goes the same way and further.
        assert!(apart[1][2] > 5.0 && apart[1][0].abs() < 1e-9 && apart[1][1].abs() < 1e-9, "{:?}", apart[1]);
        assert!(apart[2][2] > apart[1][2] + 5.0 && apart[2][0].abs() < 1e-9, "{:?}", apart[2]);
        // What is mated to nothing moves away from the rest.
        assert!(apart[3][0] > 1.0);
        // Halfway is half as far.
        assert!((exploded(&assembly, &boxes, 0.5)[2][2] - apart[2][2] / 2.0).abs() < 1e-9);
        // A part moved by hand goes that much further, and what is mated to it goes with it.
        let mut adjusted = assembly.clone();
        adjusted.explode = vec![[0.0; 3], [12.0, 0.0, 0.0], [0.0; 3], [0.0; 3]];
        let moved = exploded(&adjusted, &boxes, 1.0);
        assert!((moved[1][0] - 12.0).abs() < 1e-9 && (moved[1][2] - apart[1][2]).abs() < 1e-9);
        assert!((moved[2][0] - 12.0).abs() < 1e-9 && (moved[2][2] - apart[2][2]).abs() < 1e-9, "the pin follows its washer");
        assert_eq!(moved[3], apart[3]);
        assert!(serde_json::to_string(&adjusted).unwrap().contains(r#""explode":[[0.0,0.0,0.0],[12.0,0.0,0.0]"#) && !serde_json::to_string(&assembly).unwrap().contains("explode"));
    }
}
