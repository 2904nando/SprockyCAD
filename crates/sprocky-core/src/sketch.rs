//! Constrained 2D sketches: geometry, a constraint solver, and profile detection.
//!
//! A sketch is points, curves that reference points, and constraints. The solver
//! moves the points (and circle radii) as little as possible until every
//! constraint holds, then reports how many degrees of freedom are left.
//!
//! Point id 0 is the sketch origin. It always sits at (0, 0) and cannot move.

use crate::model::{Loop, Profile, Segment, Vec2};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

pub type Id = u32;
pub const ORIGIN: Id = 0;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct SketchGeometry {
    #[serde(default)]
    pub points: Vec<Point>,
    #[serde(default)]
    pub curves: Vec<Curve>,
    #[serde(default)]
    pub constraints: Vec<Constraint>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Point {
    pub id: Id,
    pub at: Vec2,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Curve {
    pub id: Id,
    /// Construction curves guide other geometry and never become part of a profile.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub construction: bool,
    #[serde(flatten)]
    pub kind: CurveKind,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CurveKind {
    Line { a: Id, b: Id },
    Circle { center: Id, radius: f64 },
    /// Counter-clockwise from `start` to `end`.
    Arc { center: Id, start: Id, end: Id },
    /// A smooth curve through the points, in order. It closes if the last point is the first again.
    Spline { points: Vec<Id> },
    /// An ellipse through `major` and `minor`, the ends of its two half-axes, which stay square to each other.
    Ellipse { center: Id, major: Id, minor: Id },
}

impl CurveKind {
    /// The two ends of an open curve.
    pub fn ends(&self) -> Option<(Id, Id)> {
        match self {
            CurveKind::Line { a, b } | CurveKind::Arc { start: a, end: b, .. } => Some((*a, *b)),
            CurveKind::Spline { points } if points.len() >= 2 && points.first() != points.last() => Some((points[0], points[points.len() - 1])),
            _ => None,
        }
    }
}

/// Points along an ellipse the same distance apart, starting at the end of the
/// major half-axis. The kernel fits its curve through these, and that fit is
/// only accurate when the points are evenly spaced along the curve.
pub fn ellipse_even(center: Vec2, major: Vec2, minor: Vec2, steps: usize) -> Vec<Vec2> {
    let fine = ellipse_outline(center, major, minor, 2880);
    let mut along = vec![0.0];
    for k in 0..fine.len() {
        along.push(along[k] + dist(fine[k], fine[(k + 1) % fine.len()]));
    }
    let total = along[fine.len()];
    let mut out = Vec::with_capacity(steps);
    let mut k = 0;
    for i in 0..steps {
        let want = total * i as f64 / steps as f64;
        while along[k + 1] < want {
            k += 1;
        }
        let t = (want - along[k]) / (along[k + 1] - along[k]).max(1e-18);
        let (a, b) = (fine[k], fine[(k + 1) % fine.len()]);
        out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
    }
    out
}

/// Points along an ellipse at equal angles, for drawing it.
pub fn ellipse_outline(center: Vec2, major: Vec2, minor: Vec2, steps: usize) -> Vec<Vec2> {
    let (u, v) = ([major[0] - center[0], major[1] - center[1]], [minor[0] - center[0], minor[1] - center[1]]);
    // The minor half-axis is kept square to the major one, with the length it has.
    let (lu, lv) = ((u[0] * u[0] + u[1] * u[1]).sqrt().max(1e-12), (v[0] * v[0] + v[1] * v[1]).sqrt());
    let w = [-u[1] / lu * lv, u[0] / lu * lv];
    (0..steps).map(|k| (k as f64 / steps as f64 * std::f64::consts::TAU).sin_cos()).map(|(s, c)| [center[0] + u[0] * c + w[0] * s, center[1] + u[1] * c + w[1] * s]).collect()
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Constraint {
    pub id: Id,
    #[serde(flatten)]
    pub kind: ConstraintKind,
    /// Where a dimension's value is shown, as an offset from the middle of
    /// what it measures. Display only; the solver ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<Vec2>,
}

/// `a`/`b`/`point` name points unless the variant says otherwise; `line` and
/// `circle` name curves. Lengths are millimetres, angles are degrees.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ConstraintKind {
    Coincident { a: Id, b: Id },
    Fixed { point: Id },
    Horizontal { line: Id },
    Vertical { line: Id },
    HorizontalPoints { a: Id, b: Id },
    VerticalPoints { a: Id, b: Id },
    /// `a` and `b` are lines.
    Parallel { a: Id, b: Id },
    /// `a` and `b` are lines.
    Perpendicular { a: Id, b: Id },
    /// `a` and `b` are lines.
    EqualLength { a: Id, b: Id },
    /// `a` and `b` are circles or arcs.
    EqualRadius { a: Id, b: Id },
    PointOnLine { point: Id, line: Id },
    PointOnCircle {
        point: Id,
        #[serde(alias = "curve", alias = "arc")]
        circle: Id,
    },
    Midpoint { point: Id, line: Id },
    Tangent {
        line: Id,
        #[serde(alias = "curve", alias = "arc")]
        circle: Id,
    },
    /// Points `a` and `b` mirror each other across `line`.
    Symmetric { a: Id, b: Id, line: Id },
    Distance { a: Id, b: Id, value: f64 },
    HorizontalDistance { a: Id, b: Id, value: f64 },
    VerticalDistance { a: Id, b: Id, value: f64 },
    PointLineDistance { point: Id, line: Id, value: f64 },
    Radius {
        #[serde(alias = "curve", alias = "arc")]
        circle: Id,
        value: f64,
    },
    Diameter {
        #[serde(alias = "curve", alias = "arc")]
        circle: Id,
        value: f64,
    },
    /// Angle between lines `a` and `b`.
    Angle { a: Id, b: Id, value: f64 },
}

impl ConstraintKind {
    /// The driving value, for dimensions.
    pub fn value(&self) -> Option<f64> {
        use ConstraintKind::*;
        match self {
            Distance { value, .. } | HorizontalDistance { value, .. } | VerticalDistance { value, .. } | PointLineDistance { value, .. } | Radius { value, .. } | Diameter { value, .. } | Angle { value, .. } => Some(*value),
            _ => None,
        }
    }
    pub fn set_value(&mut self, v: f64) {
        use ConstraintKind::*;
        if let Distance { value, .. } | HorizontalDistance { value, .. } | VerticalDistance { value, .. } | PointLineDistance { value, .. } | Radius { value, .. } | Diameter { value, .. } | Angle { value, .. } = self {
            *value = v;
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Nothing can move.
    FullyDefined,
    /// Some geometry can still move; `dof` says how much.
    UnderDefined,
    /// The constraints contradict each other; nothing was changed.
    OverDefined,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SolveReport {
    pub status: Status,
    /// Degrees of freedom left.
    pub dof: usize,
    /// Constraints that add nothing because others already imply them.
    pub redundant: usize,
    /// Points that can still move.
    pub free_points: Vec<Id>,
    /// Circles whose radius can still change.
    pub free_circles: Vec<Id>,
}

impl SketchGeometry {
    pub fn point(&self, id: Id) -> Option<Vec2> {
        if id == ORIGIN {
            return Some([0.0, 0.0]);
        }
        self.points.iter().find(|p| p.id == id).map(|p| p.at)
    }
    pub fn curve(&self, id: Id) -> Option<&Curve> {
        self.curves.iter().find(|c| c.id == id)
    }
    pub fn next_point_id(&self) -> Id {
        self.points.iter().map(|p| p.id).max().unwrap_or(0) + 1
    }
    pub fn next_curve_id(&self) -> Id {
        self.curves.iter().map(|c| c.id).max().unwrap_or(0) + 1
    }
    pub fn next_constraint_id(&self) -> Id {
        self.constraints.iter().map(|c| c.id).max().unwrap_or(0) + 1
    }
    /// Radius of a circle or arc.
    pub fn radius(&self, curve: Id) -> Option<f64> {
        match &self.curve(curve)?.kind {
            CurveKind::Circle { radius, .. } => Some(*radius),
            CurveKind::Arc { center, start, .. } => Some(dist(self.point(*center)?, self.point(*start)?)),
            _ => None,
        }
    }

    /// Check ids and references. Returns the first problem in plain words.
    pub fn validate(&self) -> Result<(), String> {
        let mut seen = HashSet::new();
        for p in &self.points {
            if p.id == ORIGIN {
                return Err("point id 0 is reserved for the origin".into());
            }
            if !seen.insert(p.id) {
                return Err(format!("point id {} is used twice", p.id));
            }
            if !p.at[0].is_finite() || !p.at[1].is_finite() {
                return Err(format!("point {} has a non-finite coordinate", p.id));
            }
        }
        let has_point = |id: Id| id == ORIGIN || seen.contains(&id);
        let mut curves: HashMap<Id, &CurveKind> = HashMap::new();
        for c in &self.curves {
            if curves.insert(c.id, &c.kind).is_some() {
                return Err(format!("curve id {} is used twice", c.id));
            }
            let (ok, refs): (bool, Vec<Id>) = match &c.kind {
                CurveKind::Line { a, b } => (a != b, vec![*a, *b]),
                CurveKind::Circle { center, radius } => (radius.is_finite() && *radius > 0.0, vec![*center]),
                CurveKind::Arc { center, start, end } => (center != start && center != end && start != end, vec![*center, *start, *end]),
                CurveKind::Spline { points } => (points.len() >= 2 && points.windows(2).all(|w| w[0] != w[1]) && (points.len() > 3 || points.first() != points.last()), points.clone()),
                CurveKind::Ellipse { center, major, minor } => (center != major && center != minor && major != minor, vec![*center, *major, *minor]),
            };
            if !ok {
                return Err(format!("curve {} is degenerate (zero length or radius)", c.id));
            }
            if let Some(missing) = refs.into_iter().find(|r| !has_point(*r)) {
                return Err(format!("curve {} uses point {missing}, which does not exist", c.id));
            }
        }
        let is_line = |id: Id| matches!(curves.get(&id), Some(CurveKind::Line { .. }));
        let is_round = |id: Id| matches!(curves.get(&id), Some(CurveKind::Circle { .. } | CurveKind::Arc { .. }));
        let mut ids = HashSet::new();
        for c in &self.constraints {
            if !ids.insert(c.id) {
                return Err(format!("constraint id {} is used twice", c.id));
            }
            use ConstraintKind::*;
            let ok = match &c.kind {
                Coincident { a, b } | HorizontalPoints { a, b } | VerticalPoints { a, b } => has_point(*a) && has_point(*b) && a != b,
                Fixed { point } => has_point(*point),
                Horizontal { line } | Vertical { line } => is_line(*line),
                Parallel { a, b } | Perpendicular { a, b } | EqualLength { a, b } => is_line(*a) && is_line(*b) && a != b,
                EqualRadius { a, b } => is_round(*a) && is_round(*b) && a != b,
                PointOnLine { point, line } | Midpoint { point, line } => has_point(*point) && is_line(*line),
                PointOnCircle { point, circle } => has_point(*point) && is_round(*circle),
                Tangent { line, circle } => is_line(*line) && is_round(*circle),
                Symmetric { a, b, line } => has_point(*a) && has_point(*b) && a != b && is_line(*line),
                Distance { a, b, value } | HorizontalDistance { a, b, value } | VerticalDistance { a, b, value } => has_point(*a) && has_point(*b) && a != b && value.is_finite() && *value >= 0.0,
                PointLineDistance { point, line, value } => has_point(*point) && is_line(*line) && value.is_finite() && *value >= 0.0,
                Radius { circle, value } | Diameter { circle, value } => is_round(*circle) && value.is_finite() && *value > 0.0,
                Angle { a, b, value } => is_line(*a) && is_line(*b) && a != b && value.is_finite(),
            };
            if !ok {
                return Err(format!("constraint {} refers to something that does not exist, is the wrong kind, or has a bad value", c.id));
            }
        }
        Ok(())
    }
}

fn dist(a: Vec2, b: Vec2) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

// ---------------------------------------------------------------------------
// Solver

/// Where each solver variable lives.
struct Layout {
    point_var: HashMap<Id, usize>, // index of x; y is +1
    radius_var: HashMap<Id, usize>,
    n: usize,
}

/// One scalar equation, with ids already resolved to variable slots.
#[derive(Clone, Copy)]
enum P {
    Var(usize),
    Origin,
}

struct Ctx<'a> {
    x: &'a [f64],
}
impl Ctx<'_> {
    fn p(&self, p: P) -> Vec2 {
        match p {
            P::Var(i) => [self.x[i], self.x[i + 1]],
            P::Origin => [0.0, 0.0],
        }
    }
}

#[derive(Clone, Copy)]
enum Round {
    Circle(P, usize), // center, radius var
    Arc(P, P),        // center, start
}

enum Eq {
    Dx(P, P, f64),             // b.x - a.x = v
    Dy(P, P, f64),             // b.y - a.y = v
    Dist(P, P, f64),           // |a - b| = v
    Parallel(P, P, P, P),      // lines a-b and c-d
    Perpendicular(P, P, P, P), //
    EqualLen(P, P, P, P),
    EqualRadius(Round, Round),
    OnLine(P, P, P),             // point, line a, line b
    LineDist(P, P, P, f64),      // signed distance of point from line a-b = v
    OnRound(P, Round),           // |p - c| = r
    RoundRadius(Round, f64),     // r = v
    Tangent(P, P, Round, f64),   // sign * dist(center, line) = r
    Angle(P, P, P, P, f64),      // signed angle from a-b to c-d = v (radians)
    ArcClosed(P, P, P),          // |start - c| = |end - c|
    MidOnLine(P, P, P, P),       // the middle of p-q lies on line a-b
    MirrorSquare(P, P, P, P),    // p-q is square to line a-b
    Pin(usize, f64),             // x[i] = v
}

fn sub(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] - b[0], a[1] - b[1]]
}
fn cross(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn dot2(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn len(a: Vec2) -> f64 {
    dot2(a, a).sqrt()
}
fn wrap(a: f64) -> f64 {
    let mut a = a % std::f64::consts::TAU;
    if a > std::f64::consts::PI {
        a -= std::f64::consts::TAU;
    } else if a < -std::f64::consts::PI {
        a += std::f64::consts::TAU;
    }
    a
}

impl Eq {
    fn eval(&self, c: &Ctx) -> f64 {
        let radius = |r: &Round| match *r {
            Round::Circle(_, i) => c.x[i],
            Round::Arc(center, start) => dist(c.p(center), c.p(start)),
        };
        let center = |r: &Round| match *r {
            Round::Circle(p, _) | Round::Arc(p, _) => c.p(p),
        };
        let eps = 1e-12;
        match self {
            Eq::Dx(a, b, v) => c.p(*b)[0] - c.p(*a)[0] - v,
            Eq::Dy(a, b, v) => c.p(*b)[1] - c.p(*a)[1] - v,
            Eq::Dist(a, b, v) => dist(c.p(*a), c.p(*b)) - v,
            Eq::Parallel(a, b, p, q) => {
                let (d1, d2) = (sub(c.p(*b), c.p(*a)), sub(c.p(*q), c.p(*p)));
                cross(d1, d2) / (len(d1) * len(d2) + eps) * (len(d1) + len(d2)) * 0.5
            }
            Eq::Perpendicular(a, b, p, q) => {
                let (d1, d2) = (sub(c.p(*b), c.p(*a)), sub(c.p(*q), c.p(*p)));
                dot2(d1, d2) / (len(d1) * len(d2) + eps) * (len(d1) + len(d2)) * 0.5
            }
            Eq::EqualLen(a, b, p, q) => dist(c.p(*a), c.p(*b)) - dist(c.p(*p), c.p(*q)),
            Eq::EqualRadius(r1, r2) => radius(r1) - radius(r2),
            Eq::OnLine(p, a, b) => {
                let d = sub(c.p(*b), c.p(*a));
                cross(sub(c.p(*p), c.p(*a)), d) / (len(d) + eps)
            }
            Eq::LineDist(p, a, b, v) => {
                let d = sub(c.p(*b), c.p(*a));
                cross(sub(c.p(*p), c.p(*a)), d) / (len(d) + eps) - v
            }
            Eq::OnRound(p, r) => dist(c.p(*p), center(r)) - radius(r),
            Eq::RoundRadius(r, v) => radius(r) - v,
            Eq::Tangent(a, b, r, sign) => {
                let d = sub(c.p(*b), c.p(*a));
                sign * cross(sub(center(r), c.p(*a)), d) / (len(d) + eps) - radius(r)
            }
            Eq::Angle(a, b, p, q, v) => {
                let (d1, d2) = (sub(c.p(*b), c.p(*a)), sub(c.p(*q), c.p(*p)));
                wrap(cross(d1, d2).atan2(dot2(d1, d2)) - v) * (len(d1) + len(d2)) * 0.5
            }
            Eq::MidOnLine(p, q, a, b) => {
                let d = sub(c.p(*b), c.p(*a));
                let (p, q) = (c.p(*p), c.p(*q));
                let mid = [(p[0] + q[0]) * 0.5, (p[1] + q[1]) * 0.5];
                cross(sub(mid, c.p(*a)), d) / (len(d) + eps)
            }
            Eq::MirrorSquare(p, q, a, b) => {
                let d = sub(c.p(*b), c.p(*a));
                dot2(sub(c.p(*q), c.p(*p)), d) / (len(d) + eps)
            }
            Eq::ArcClosed(center, s, e) => dist(c.p(*center), c.p(*s)) - dist(c.p(*center), c.p(*e)),
            Eq::Pin(i, v) => c.x[*i] - v,
        }
    }
}

fn build(g: &SketchGeometry) -> (Layout, Vec<f64>, Vec<Eq>) {
    let mut layout = Layout { point_var: HashMap::new(), radius_var: HashMap::new(), n: 0 };
    let mut x = Vec::new();
    for p in &g.points {
        layout.point_var.insert(p.id, x.len());
        x.extend_from_slice(&p.at);
    }
    for c in &g.curves {
        if let CurveKind::Circle { radius, .. } = c.kind {
            layout.radius_var.insert(c.id, x.len());
            x.push(radius);
        }
    }
    layout.n = x.len();

    let pt = |id: Id| if id == ORIGIN { P::Origin } else { P::Var(layout.point_var[&id]) };
    let line = |id: Id| match g.curve(id).map(|c| &c.kind) {
        Some(CurveKind::Line { a, b }) => (pt(*a), pt(*b)),
        _ => unreachable!("validated"),
    };
    let round = |id: Id| match g.curve(id).map(|c| &c.kind) {
        Some(CurveKind::Circle { center, .. }) => Round::Circle(pt(*center), layout.radius_var[&id]),
        Some(CurveKind::Arc { center, start, .. }) => Round::Arc(pt(*center), pt(*start)),
        _ => unreachable!("validated"),
    };
    let here = Ctx { x: &x };
    // Signed dimensions keep the side the geometry is on now, so a 20 mm
    // dimension never flips the sketch over.
    let side = |v: f64| if v < 0.0 { -1.0 } else { 1.0 };

    let mut eqs = Vec::new();
    for c in &g.curves {
        if let CurveKind::Arc { center, start, end } = c.kind {
            eqs.push(Eq::ArcClosed(pt(center), pt(start), pt(end)));
        }
        if let CurveKind::Ellipse { center, major, minor } = c.kind {
            eqs.push(Eq::Perpendicular(pt(center), pt(major), pt(center), pt(minor)));
        }
    }
    for c in &g.constraints {
        use ConstraintKind::*;
        match &c.kind {
            Coincident { a, b } => {
                eqs.push(Eq::Dx(pt(*a), pt(*b), 0.0));
                eqs.push(Eq::Dy(pt(*a), pt(*b), 0.0));
            }
            Fixed { point } => {
                if let P::Var(i) = pt(*point) {
                    eqs.push(Eq::Pin(i, x[i]));
                    eqs.push(Eq::Pin(i + 1, x[i + 1]));
                }
            }
            Horizontal { line: l } => {
                let (a, b) = line(*l);
                eqs.push(Eq::Dy(a, b, 0.0));
            }
            Vertical { line: l } => {
                let (a, b) = line(*l);
                eqs.push(Eq::Dx(a, b, 0.0));
            }
            HorizontalPoints { a, b } => eqs.push(Eq::Dy(pt(*a), pt(*b), 0.0)),
            VerticalPoints { a, b } => eqs.push(Eq::Dx(pt(*a), pt(*b), 0.0)),
            Parallel { a, b } => {
                let ((a1, a2), (b1, b2)) = (line(*a), line(*b));
                eqs.push(Eq::Parallel(a1, a2, b1, b2));
            }
            Perpendicular { a, b } => {
                let ((a1, a2), (b1, b2)) = (line(*a), line(*b));
                eqs.push(Eq::Perpendicular(a1, a2, b1, b2));
            }
            EqualLength { a, b } => {
                let ((a1, a2), (b1, b2)) = (line(*a), line(*b));
                eqs.push(Eq::EqualLen(a1, a2, b1, b2));
            }
            EqualRadius { a, b } => eqs.push(Eq::EqualRadius(round(*a), round(*b))),
            PointOnLine { point, line: l } => {
                let (a, b) = line(*l);
                eqs.push(Eq::OnLine(pt(*point), a, b));
            }
            PointOnCircle { point, circle } => eqs.push(Eq::OnRound(pt(*point), round(*circle))),
            Midpoint { point, line: l } => {
                let (a, b) = line(*l);
                // On the line, and the same distance from both ends.
                let p = pt(*point);
                eqs.push(Eq::OnLine(p, a, b));
                eqs.push(Eq::EqualLen(p, a, p, b));
            }
            Tangent { line: l, circle } => {
                let (a, b) = line(*l);
                // An arc that ends on the line touches it there, so tangency is
                // "the radius to that end is square to the line". The distance
                // form below has no slope at exactly that point and would leave
                // the solver unable to tell which way to move.
                if let (Some(CurveKind::Line { a: la, b: lb }), Some(CurveKind::Arc { center, start, end })) = (g.curve(*l).map(|c| &c.kind), g.curve(*circle).map(|c| &c.kind)) {
                    if let Some(shared) = [start, end].into_iter().find(|p| *p == la || *p == lb) {
                        eqs.push(Eq::Perpendicular(pt(*center), pt(*shared), a, b));
                        continue;
                    }
                }
                let r = round(*circle);
                let center = match r {
                    Round::Circle(p, _) | Round::Arc(p, _) => here.p(p),
                };
                let s = side(cross(sub(center, here.p(a)), sub(here.p(b), here.p(a))));
                eqs.push(Eq::Tangent(a, b, r, s));
            }
            Symmetric { a, b, line: l } => {
                // The line joining them is square to the mirror line, and its middle lies on it.
                let (la, lb) = line(*l);
                eqs.push(Eq::MirrorSquare(pt(*a), pt(*b), la, lb));
                eqs.push(Eq::MidOnLine(pt(*a), pt(*b), la, lb));
            }
            Distance { a, b, value } => eqs.push(Eq::Dist(pt(*a), pt(*b), *value)),
            HorizontalDistance { a, b, value } => {
                let s = side(here.p(pt(*b))[0] - here.p(pt(*a))[0]);
                eqs.push(Eq::Dx(pt(*a), pt(*b), s * value));
            }
            VerticalDistance { a, b, value } => {
                let s = side(here.p(pt(*b))[1] - here.p(pt(*a))[1]);
                eqs.push(Eq::Dy(pt(*a), pt(*b), s * value));
            }
            PointLineDistance { point, line: l, value } => {
                let (a, b) = line(*l);
                let s = side(cross(sub(here.p(pt(*point)), here.p(a)), sub(here.p(b), here.p(a))));
                eqs.push(Eq::LineDist(pt(*point), a, b, s * value));
            }
            Radius { circle, value } => eqs.push(Eq::RoundRadius(round(*circle), *value)),
            Diameter { circle, value } => eqs.push(Eq::RoundRadius(round(*circle), value / 2.0)),
            Angle { a, b, value } => {
                let ((a1, a2), (b1, b2)) = (line(*a), line(*b));
                let (d1, d2) = (sub(here.p(a2), here.p(a1)), sub(here.p(b2), here.p(b1)));
                let s = side(cross(d1, d2).atan2(dot2(d1, d2)));
                eqs.push(Eq::Angle(a1, a2, b1, b2, s * value.to_radians()));
            }
        }
    }
    (layout, x, eqs)
}

fn residuals(eqs: &[Eq], x: &[f64]) -> Vec<f64> {
    let c = Ctx { x };
    eqs.iter().map(|e| e.eval(&c)).collect()
}

/// Jacobian by central differences, row-major `m x n`.
fn jacobian(eqs: &[Eq], x: &mut [f64]) -> Vec<f64> {
    let (m, n) = (eqs.len(), x.len());
    let mut j = vec![0.0; m * n];
    for col in 0..n {
        let keep = x[col];
        let h = 1e-6 * keep.abs().max(1.0);
        x[col] = keep + h;
        let plus = residuals(eqs, x);
        x[col] = keep - h;
        let minus = residuals(eqs, x);
        x[col] = keep;
        for row in 0..m {
            j[row * n + col] = (plus[row] - minus[row]) / (2.0 * h);
        }
    }
    j
}

/// Solve `a * y = b` for a symmetric positive (semi-)definite `a` (m x m), in place.
fn solve_dense(a: &mut [f64], b: &mut [f64], m: usize) -> bool {
    for k in 0..m {
        let mut pivot = k;
        for r in k + 1..m {
            if a[r * m + k].abs() > a[pivot * m + k].abs() {
                pivot = r;
            }
        }
        if a[pivot * m + k].abs() < 1e-300 {
            return false;
        }
        if pivot != k {
            for c in 0..m {
                a.swap(k * m + c, pivot * m + c);
            }
            b.swap(k, pivot);
        }
        for r in k + 1..m {
            let f = a[r * m + k] / a[k * m + k];
            if f != 0.0 {
                for c in k..m {
                    a[r * m + c] -= f * a[k * m + c];
                }
                b[r] -= f * b[k];
            }
        }
    }
    for k in (0..m).rev() {
        let mut s = b[k];
        for c in k + 1..m {
            s -= a[k * m + c] * b[c];
        }
        b[k] = s / a[k * m + k];
    }
    true
}

/// Reduced row echelon form of `j` (m x n). Returns the pivot column of each kept row.
fn rref(j: &mut [f64], m: usize, n: usize) -> Vec<usize> {
    let scale = j.iter().fold(0.0f64, |a, v| a.max(v.abs())).max(1e-300);
    let tol = 1e-7 * scale;
    let mut pivots = Vec::new();
    let mut row = 0;
    for col in 0..n {
        if row >= m {
            break;
        }
        let mut best = row;
        for r in row + 1..m {
            if j[r * n + col].abs() > j[best * n + col].abs() {
                best = r;
            }
        }
        if j[best * n + col].abs() <= tol {
            continue;
        }
        if best != row {
            for c in 0..n {
                j.swap(row * n + c, best * n + c);
            }
        }
        let p = j[row * n + col];
        for c in 0..n {
            j[row * n + c] /= p;
        }
        for r in 0..m {
            if r != row {
                let f = j[r * n + col];
                if f != 0.0 {
                    for c in 0..n {
                        j[r * n + c] -= f * j[row * n + c];
                    }
                }
            }
        }
        pivots.push(col);
        row += 1;
    }
    pivots
}

const TOLERANCE: f64 = 1e-8;

/// Solve the sketch in place.
///
/// `drag` asks for a point to be at a position: the solver puts it there and
/// lets the rest follow, as far as the constraints allow. If the constraints
/// contradict each other the geometry is left untouched and the status is
/// `OverDefined`.
pub fn solve(g: &mut SketchGeometry, drag: Option<(Id, Vec2)>) -> SolveReport {
    let (layout, mut x, eqs) = build(g);
    let n = layout.n;
    let m = eqs.len();

    // Weights: a dragged point resists moving away from where the cursor put it.
    let mut inv_w = vec![1.0; n];
    if let Some((id, target)) = drag {
        if let Some(&i) = layout.point_var.get(&id) {
            x[i] = target[0];
            x[i + 1] = target[1];
            inv_w[i] = 1e-6;
            inv_w[i + 1] = 1e-6;
        }
    }

    let norm = |r: &[f64]| r.iter().fold(0.0f64, |a, v| a.max(v.abs()));
    let mut r = residuals(&eqs, &x);
    let mut converged = norm(&r) < TOLERANCE;
    let mut lambda = 1e-10;
    for _ in 0..200 {
        if converged || m == 0 || n == 0 {
            break;
        }
        let j = jacobian(&eqs, &mut x);
        // Minimum-norm step: dx = W^-1 J^T (J W^-1 J^T + lambda I)^-1 (-r)
        let mut a = vec![0.0; m * m];
        for p in 0..m {
            for q in p..m {
                let mut s = 0.0;
                for k in 0..n {
                    s += j[p * n + k] * inv_w[k] * j[q * n + k];
                }
                a[p * m + q] = s;
                a[q * m + p] = s;
            }
        }
        let trace = (0..m).map(|p| a[p * m + p]).fold(0.0f64, f64::max).max(1e-12);
        for p in 0..m {
            a[p * m + p] += lambda * trace;
        }
        let mut y: Vec<f64> = r.iter().map(|v| -v).collect();
        if !solve_dense(&mut a, &mut y, m) {
            lambda *= 100.0;
            continue;
        }
        let mut dx = vec![0.0; n];
        for k in 0..n {
            let mut s = 0.0;
            for p in 0..m {
                s += j[p * n + k] * y[p];
            }
            dx[k] = inv_w[k] * s;
        }
        // Back off until the step actually helps.
        let before = r.iter().map(|v| v * v).sum::<f64>();
        let mut t = 1.0;
        let mut improved = false;
        while t > 1e-6 {
            let trial: Vec<f64> = x.iter().zip(&dx).map(|(a, d)| a + t * d).collect();
            let rt = residuals(&eqs, &trial);
            if rt.iter().all(|v| v.is_finite()) && rt.iter().map(|v| v * v).sum::<f64>() < before {
                x = trial;
                r = rt;
                improved = true;
                break;
            }
            t *= 0.5;
        }
        if !improved {
            lambda *= 100.0;
            if lambda > 1e6 {
                break;
            }
            continue;
        }
        lambda = (lambda * 0.3).max(1e-12);
        converged = norm(&r) < TOLERANCE;
    }

    // Circles must keep a positive radius.
    let radii_ok = layout.radius_var.values().all(|&i| x[i] > 1e-9);
    if !converged || !radii_ok {
        // Leave the geometry alone and describe it as it stands.
        let (_, mut x0, eqs0) = build(g);
        let mut j = jacobian(&eqs0, &mut x0);
        let rank = rref(&mut j, eqs0.len(), n).len();
        return SolveReport { status: Status::OverDefined, dof: n - rank, redundant: eqs0.len() - rank, free_points: vec![], free_circles: vec![] };
    }

    // Degrees of freedom from the rank of the Jacobian at the solution.
    let mut j = jacobian(&eqs, &mut x);
    let pivots = rref(&mut j, m, n);
    let rank = pivots.len();
    let mut free = vec![false; n];
    let is_pivot: HashSet<usize> = pivots.iter().copied().collect();
    for col in 0..n {
        if is_pivot.contains(&col) {
            continue;
        }
        free[col] = true; // the null-space vector for this column...
        for (row, &pc) in pivots.iter().enumerate() {
            if j[row * n + col].abs() > 1e-6 {
                free[pc] = true; // ...also moves these pivot variables
            }
        }
    }

    for p in &mut g.points {
        let i = layout.point_var[&p.id];
        p.at = [x[i], x[i + 1]];
    }
    for c in &mut g.curves {
        if let CurveKind::Circle { radius, .. } = &mut c.kind {
            *radius = x[layout.radius_var[&c.id]];
        }
    }
    let mut free_points: Vec<Id> = layout.point_var.iter().filter(|(_, &i)| free[i] || free[i + 1]).map(|(id, _)| *id).collect();
    free_points.sort_unstable();
    let mut free_circles: Vec<Id> = layout.radius_var.iter().filter(|(_, &i)| free[i]).map(|(id, _)| *id).collect();
    free_circles.sort_unstable();
    let dof = n - rank;
    SolveReport { status: if dof == 0 { Status::FullyDefined } else { Status::UnderDefined }, dof, redundant: m - rank, free_points, free_circles }
}

// ---------------------------------------------------------------------------
// Profiles: turn closed chains of curves into regions that can be extruded.

/// The closed regions of a sketch. Loops inside other loops become holes.
/// Construction curves are ignored. Open or branching chains are an error.
/// The one chain of curves in a sketch, for a sweep to follow: where it starts,
/// the pieces in order, and whether it closes on itself.
pub fn path(g: &SketchGeometry) -> Result<(Vec2, Vec<Segment>, bool), String> {
    let curves: Vec<&Curve> = g.curves.iter().filter(|c| !c.construction).collect();
    let ends = |c: &Curve| c.kind.ends();
    if curves.is_empty() || curves.iter().any(|c| ends(c).is_none()) {
        return Err("a path is a chain of lines, arcs and open splines (no closed curves)".into());
    }
    let degree = |p: Id| curves.iter().filter(|c| ends(c).is_some_and(|(a, b)| a == p || b == p)).count();
    let all_ends: Vec<Id> = curves.iter().flat_map(|c| ends(c).map(|(a, b)| [a, b]).unwrap_or_default()).collect();
    if all_ends.iter().any(|p| degree(*p) > 2) {
        return Err("the path branches; it must be one chain".into());
    }
    let loose: Vec<Id> = all_ends.iter().copied().filter(|p| degree(*p) == 1).collect();
    let closed = loose.is_empty();
    if !closed && loose.len() != 2 {
        return Err("the path is in several pieces; it must be one chain".into());
    }
    let first = if closed { all_ends[0] } else { loose[0] };
    let (mut at, mut used, mut segments) = (first, vec![false; curves.len()], Vec::new());
    while let Some(i) = (0..curves.len()).find(|i| !used[*i] && ends(curves[*i]).is_some_and(|(a, b)| a == at || b == at)) {
        used[i] = true;
        let (a, b) = ends(curves[i]).expect("checked");
        let next = if a == at { b } else { a };
        let to = g.point(next).ok_or("missing point")?;
        segments.push(match &curves[i].kind {
            CurveKind::Spline { points } => {
                let mut inner: Vec<Vec2> = points[1..points.len() - 1].iter().filter_map(|p| g.point(*p)).collect();
                if a != at {
                    inner.reverse();
                }
                Segment::Spline { through: inner, to }
            }
            &CurveKind::Arc { center, start, end } => {
                let (c, s, e) = (g.point(center).ok_or("missing point")?, g.point(start).ok_or("missing point")?, g.point(end).ok_or("missing point")?);
                let a0 = (s[1] - c[1]).atan2(s[0] - c[0]);
                let mut a1 = (e[1] - c[1]).atan2(e[0] - c[0]);
                if a1 <= a0 {
                    a1 += std::f64::consts::TAU;
                }
                let (r, mid) = (dist(c, s), (a0 + a1) / 2.0);
                Segment::Arc { via: [c[0] + r * mid.cos(), c[1] + r * mid.sin()], to }
            }
            _ => Segment::Line { to },
        });
        at = next;
    }
    if used.iter().any(|u| !u) {
        return Err("the path is in several pieces; it must be one chain".into());
    }
    Ok((g.point(first).ok_or("missing point")?, segments, closed))
}

pub fn profiles(g: &SketchGeometry) -> Result<Vec<Profile>, String> {
    // Points joined by a coincident constraint count as one vertex.
    let mut parent: HashMap<Id, Id> = HashMap::new();
    fn find(parent: &mut HashMap<Id, Id>, a: Id) -> Id {
        let p = *parent.get(&a).unwrap_or(&a);
        if p == a {
            a
        } else {
            let root = find(parent, p);
            parent.insert(a, root);
            root
        }
    }
    for c in &g.constraints {
        if let ConstraintKind::Coincident { a, b } = c.kind {
            let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
            if ra != rb {
                parent.insert(ra, rb);
            }
        }
    }

    struct Edge {
        ends: [Id; 2],
        curve: Id,
    }
    let mut edges = Vec::new();
    let mut loops: Vec<(Loop, Vec<Vec2>)> = Vec::new(); // loop + polygon outline for nesting tests
    for c in g.curves.iter().filter(|c| !c.construction) {
        match &c.kind {
            CurveKind::Circle { center, radius } => {
                let ctr = g.point(*center).ok_or("missing point")?;
                let outline = (0..48).map(|k| (k as f64 / 48.0 * std::f64::consts::TAU).sin_cos()).map(|(s, co)| [ctr[0] + radius * co, ctr[1] + radius * s]).collect();
                loops.push((Loop::Circle { center: ctr, radius: *radius }, outline));
            }
            CurveKind::Ellipse { center, major, minor } => {
                let outline = ellipse_even(g.point(*center).ok_or("missing point")?, g.point(*major).ok_or("missing point")?, g.point(*minor).ok_or("missing point")?, 64);
                loops.push((Loop::Spline { points: outline.clone() }, outline));
            }
            // A spline that returns to its first point is an outline by itself.
            CurveKind::Spline { points } if points.first() == points.last() => {
                let outline: Vec<Vec2> = points[..points.len() - 1].iter().filter_map(|p| g.point(*p)).collect();
                loops.push((Loop::Spline { points: outline.clone() }, outline));
            }
            kind => {
                let (a, b) = kind.ends().ok_or("a curve has no ends")?;
                edges.push(Edge { ends: [find(&mut parent, a), find(&mut parent, b)], curve: c.id });
            }
        }
    }

    let mut at_vertex: BTreeMap<Id, Vec<usize>> = BTreeMap::new();
    for (i, e) in edges.iter().enumerate() {
        at_vertex.entry(e.ends[0]).or_default().push(i);
        at_vertex.entry(e.ends[1]).or_default().push(i);
    }
    if let Some((v, list)) = at_vertex.iter().find(|(_, l)| l.len() != 2) {
        return Err(if list.len() == 1 {
            format!("the sketch has an open end at point {v}; close the outline or mark the curve as construction")
        } else {
            format!("{} curves meet at point {v}; an outline may not branch", list.len())
        });
    }

    let arc_mid = |curve: Id| -> Option<Vec2> {
        let CurveKind::Arc { center, start, end } = g.curve(curve)?.kind else { return None };
        let (c, s, e) = (g.point(center)?, g.point(start)?, g.point(end)?);
        let a0 = (s[1] - c[1]).atan2(s[0] - c[0]);
        let mut a1 = (e[1] - c[1]).atan2(e[0] - c[0]);
        if a1 <= a0 {
            a1 += std::f64::consts::TAU;
        }
        let (r, mid) = (dist(c, s), (a0 + a1) / 2.0);
        Some([c[0] + r * mid.cos(), c[1] + r * mid.sin()])
    };
    let ends_of = |edge: &Edge| g.curve(edge.curve).and_then(|c| c.kind.ends()).expect("edges have ends");
    let position = |vertex: Id, edge: &Edge| -> Vec2 {
        // Any original point merged into this vertex will do; they coincide once solved.
        let (a, b) = ends_of(edge);
        g.point(if edge.ends[0] == vertex { a } else { b }).unwrap_or([0.0, 0.0])
    };

    let mut used = vec![false; edges.len()];
    for first in 0..edges.len() {
        if used[first] {
            continue;
        }
        let start_vertex = edges[first].ends[0];
        let start = position(start_vertex, &edges[first]);
        let (mut vertex, mut edge) = (start_vertex, first);
        let mut segments = Vec::new();
        let mut outline = vec![start];
        loop {
            used[edge] = true;
            let e = &edges[edge];
            let forward = e.ends[0] == vertex;
            let next_vertex = if forward { e.ends[1] } else { e.ends[0] };
            let (a, b) = ends_of(e);
            let to = g.point(if forward { b } else { a }).unwrap_or([0.0, 0.0]);
            match (&g.curve(e.curve).expect("edge curve").kind, arc_mid(e.curve)) {
                (CurveKind::Spline { points }, _) => {
                    let mut through: Vec<Vec2> = points[1..points.len() - 1].iter().filter_map(|p| g.point(*p)).collect();
                    if !forward {
                        through.reverse();
                    }
                    outline.extend(through.iter().copied());
                    segments.push(Segment::Spline { through, to });
                }
                (_, Some(via)) => {
                    outline.push(via);
                    segments.push(Segment::Arc { via, to });
                }
                _ => segments.push(Segment::Line { to }),
            }
            outline.push(to);
            vertex = next_vertex;
            if vertex == start_vertex {
                break;
            }
            edge = *at_vertex[&vertex].iter().find(|&&i| !used[i]).ok_or("the outline does not close")?;
        }
        loops.push((Loop::Path { start, segments }, outline));
    }
    if loops.is_empty() {
        return Err("the sketch has no closed outline to extrude".into());
    }

    // Nesting by even-odd depth: depth 0 is material, depth 1 a hole in it, depth 2 material again.
    let inside = |p: Vec2, poly: &[Vec2]| {
        let mut hit = false;
        let mut j = poly.len() - 1;
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[j]);
            if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
                hit = !hit;
            }
            j = i;
        }
        hit
    };
    let area = |poly: &[Vec2]| (0..poly.len()).map(|i| cross(poly[i], poly[(i + 1) % poly.len()])).sum::<f64>().abs() / 2.0;
    let count = loops.len();
    let containers: Vec<Vec<usize>> = (0..count).map(|i| (0..count).filter(|&k| k != i && inside(loops[i].1[0], &loops[k].1)).collect()).collect();
    let mut result: Vec<(usize, Profile)> = Vec::new();
    for i in 0..count {
        if containers[i].len() % 2 == 0 {
            result.push((i, Profile { outer: loops[i].0.clone(), holes: vec![] }));
        }
    }
    for i in 0..count {
        if containers[i].len() % 2 == 1 {
            // The hole belongs to the smallest loop around it.
            let owner = containers[i].iter().copied().filter(|k| containers[*k].len() + 1 == containers[i].len()).min_by(|a, b| area(&loops[*a].1).total_cmp(&area(&loops[*b].1)));
            if let Some(owner) = owner {
                if let Some((_, profile)) = result.iter_mut().find(|(k, _)| *k == owner) {
                    profile.holes.push(loops[i].0.clone());
                }
            }
        }
    }
    Ok(result.into_iter().map(|(_, p)| p).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ConstraintKind::*;

    fn pt(id: Id, x: f64, y: f64) -> Point {
        Point { id, at: [x, y] }
    }
    fn line(id: Id, a: Id, b: Id) -> Curve {
        Curve { id, construction: false, kind: CurveKind::Line { a, b } }
    }
    fn con(id: Id, kind: ConstraintKind) -> Constraint {
        Constraint { id, kind, label: None }
    }
    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    /// A sloppy quadrilateral with corner 1 near the origin.
    fn rough_rectangle() -> SketchGeometry {
        SketchGeometry {
            points: vec![pt(1, 0.3, -0.2), pt(2, 38.0, 1.5), pt(3, 41.0, 27.0), pt(4, -1.0, 31.0)],
            curves: vec![line(1, 1, 2), line(2, 2, 3), line(3, 3, 4), line(4, 4, 1)],
            constraints: vec![],
        }
    }

    #[test]
    fn rectangle_becomes_exact_and_fully_defined() {
        let mut g = rough_rectangle();
        g.constraints = vec![
            con(1, Coincident { a: 1, b: ORIGIN }),
            con(2, Horizontal { line: 1 }),
            con(3, Vertical { line: 2 }),
            con(4, Horizontal { line: 3 }),
            con(5, Vertical { line: 4 }),
            con(6, Distance { a: 1, b: 2, value: 40.0 }),
            con(7, Distance { a: 2, b: 3, value: 30.0 }),
        ];
        g.validate().unwrap();
        let report = solve(&mut g, None);
        assert_eq!(report.status, Status::FullyDefined);
        assert_eq!((report.dof, report.redundant), (0, 0));
        let p = |id| g.point(id).unwrap();
        assert!(near(p(1)[0], 0.0) && near(p(1)[1], 0.0));
        assert!(near(p(2)[0], 40.0) && near(p(2)[1], 0.0));
        assert!(near(p(3)[0], 40.0) && near(p(3)[1], 30.0));
        assert!(near(p(4)[0], 0.0) && near(p(4)[1], 30.0));
    }

    #[test]
    fn degrees_of_freedom_are_counted() {
        let mut g = rough_rectangle();
        assert_eq!(solve(&mut g, None).dof, 8); // four free points
        g.constraints = vec![con(1, Horizontal { line: 1 }), con(2, Vertical { line: 2 }), con(3, Horizontal { line: 3 }), con(4, Vertical { line: 4 })];
        let report = solve(&mut g, None);
        assert_eq!(report.status, Status::UnderDefined);
        assert_eq!(report.dof, 4); // position (2) + width + height
        assert_eq!(report.free_points, vec![1, 2, 3, 4]);
        g.constraints.push(con(5, Coincident { a: 1, b: ORIGIN }));
        let report = solve(&mut g, None);
        assert_eq!(report.dof, 2);
        assert_eq!(report.free_points, vec![2, 3, 4]); // corner 1 is now pinned
    }

    #[test]
    fn under_defined_solve_moves_things_as_little_as_possible() {
        let mut g = rough_rectangle();
        g.constraints = vec![con(1, Horizontal { line: 1 })];
        solve(&mut g, None);
        // Only the two ends of line 1 moved, and they met in the middle.
        assert!(near(g.point(1).unwrap()[1], 0.65) && near(g.point(2).unwrap()[1], 0.65));
        assert_eq!(g.point(3).unwrap(), [41.0, 27.0]);
    }

    #[test]
    fn contradictions_are_reported_and_change_nothing() {
        let mut g = rough_rectangle();
        g.constraints = vec![con(1, Distance { a: 1, b: 2, value: 40.0 }), con(2, Distance { a: 1, b: 2, value: 55.0 })];
        let before = g.clone();
        assert_eq!(solve(&mut g, None).status, Status::OverDefined);
        assert_eq!(g, before);
    }

    #[test]
    fn redundant_constraints_are_counted_not_fatal() {
        let mut g = rough_rectangle();
        g.constraints = vec![con(1, Horizontal { line: 1 }), con(2, Horizontal { line: 3 }), con(3, Parallel { a: 1, b: 3 })];
        let report = solve(&mut g, None);
        assert_ne!(report.status, Status::OverDefined);
        assert_eq!(report.redundant, 1);
    }

    #[test]
    fn dimensions_keep_their_side() {
        // Point 2 is to the LEFT of point 1; a horizontal dimension must not flip it.
        let mut g = SketchGeometry { points: vec![pt(1, 0.0, 0.0), pt(2, -12.0, 3.0)], curves: vec![], constraints: vec![con(1, Fixed { point: 1 }), con(2, HorizontalDistance { a: 1, b: 2, value: 20.0 })] };
        solve(&mut g, None);
        assert!(near(g.point(2).unwrap()[0], -20.0));
    }

    #[test]
    fn splines_and_ellipses_make_outlines() {
        // A "D": a straight side closed by a spline bulging to the right, with an ellipse inside it.
        let mut g = SketchGeometry {
            points: vec![Point { id: 1, at: [0.0, 40.0] }, Point { id: 2, at: [25.0, 30.0] }, Point { id: 3, at: [25.0, 10.0] }, Point { id: 4, at: [10.0, 20.0] }, Point { id: 5, at: [16.0, 20.5] }, Point { id: 6, at: [10.3, 24.0] }],
            curves: vec![
                line(1, ORIGIN, 1),
                Curve { id: 2, construction: false, kind: CurveKind::Spline { points: vec![1, 2, 3, ORIGIN] } },
                Curve { id: 3, construction: false, kind: CurveKind::Ellipse { center: 4, major: 5, minor: 6 } },
            ],
            constraints: vec![],
        };
        g.validate().unwrap();
        let report = solve(&mut g, None);
        assert_eq!(report.dof, 2 * 6 - 1, "every point free, less the ellipse's square axes");
        // The solver squared the axes up.
        let (c, a, b) = (g.point(4).unwrap(), g.point(5).unwrap(), g.point(6).unwrap());
        assert!(dot2(sub(a, c), sub(b, c)).abs() < 1e-5);
        let found = profiles(&g).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].holes.len(), 1, "the ellipse is a hole in the D");
        let Loop::Path { segments, .. } = &found[0].outer else { panic!("{:?}", found[0].outer) };
        assert!(segments.iter().any(|s| matches!(s, Segment::Spline { through, .. } if through.len() == 2)));
        assert!(matches!(&found[0].holes[0], Loop::Spline { points } if points.len() == 64));
        // The ellipse passes through the ends of both half-axes.
        let outline = ellipse_outline(c, a, b, 4);
        assert!(dist(outline[0], a) < 1e-9 && dist(outline[1], b) < 1e-6, "{outline:?}");
        // An open spline with nothing closing it is reported as open.
        g.curves.remove(0);
        assert!(profiles(&g).unwrap_err().contains("open end"));
    }

    #[test]
    fn symmetric_points_mirror_each_other() {
        // A slanted mirror line through the origin and a point dragged about: its twin follows.
        let mut g = SketchGeometry {
            points: vec![Point { id: 1, at: [10.0, 10.0] }, Point { id: 2, at: [4.0, 1.0] }, Point { id: 3, at: [0.0, 5.0] }],
            curves: vec![Curve { id: 1, construction: true, kind: CurveKind::Line { a: ORIGIN, b: 1 } }],
            constraints: vec![con(1, ConstraintKind::Fixed { point: 1 }), con(2, ConstraintKind::Symmetric { a: 2, b: 3, line: 1 })],
        };
        let report = solve(&mut g, Some((2, [6.0, 2.0])));
        assert_eq!((report.dof, report.redundant), (2, 0));
        let (p, q) = (g.point(2).unwrap(), g.point(3).unwrap());
        // Mirroring across y = x swaps the coordinates.
        assert!((p[0] - q[1]).abs() < 1e-6 && (p[1] - q[0]).abs() < 1e-6, "{p:?} {q:?}");
        assert!((p[0] - 6.0).abs() < 0.05 && (p[1] - 2.0).abs() < 0.05, "{p:?}");
    }

    #[test]
    fn circle_tangent_radius_and_angle() {
        let mut g = SketchGeometry {
            points: vec![pt(1, 0.0, 0.0), pt(2, 30.0, 0.0), pt(3, 14.0, 9.0), pt(4, 20.0, 18.0)],
            curves: vec![line(1, 1, 2), Curve { id: 2, construction: false, kind: CurveKind::Circle { center: 3, radius: 7.0 } }, line(3, 1, 4)],
            constraints: vec![
                con(1, Fixed { point: 1 }),
                con(2, Horizontal { line: 1 }),
                con(3, Tangent { line: 1, circle: 2 }),
                con(4, Diameter { circle: 2, value: 10.0 }),
                con(5, Angle { a: 1, b: 3, value: 30.0 }),
            ],
        };
        g.validate().unwrap();
        assert_ne!(solve(&mut g, None).status, Status::OverDefined);
        assert!(near(g.radius(2).unwrap(), 5.0));
        assert!(near(g.point(3).unwrap()[1], 5.0)); // centre sits one radius above the line
        let p4 = g.point(4).unwrap();
        assert!(near(p4[1].atan2(p4[0]).to_degrees(), 30.0));
    }

    #[test]
    fn dragging_a_point_respects_constraints() {
        let mut g = rough_rectangle();
        g.constraints = vec![
            con(1, Coincident { a: 1, b: ORIGIN }),
            con(2, Horizontal { line: 1 }),
            con(3, Vertical { line: 2 }),
            con(4, Horizontal { line: 3 }),
            con(5, Vertical { line: 4 }),
        ];
        solve(&mut g, None);
        // Drag the far corner: the rectangle resizes, the origin corner stays put.
        let report = solve(&mut g, Some((3, [60.0, 45.0])));
        assert_eq!(report.status, Status::UnderDefined);
        let close = |a: f64, b: f64| (a - b).abs() < 1e-2; // the dragged point follows the cursor closely, not exactly
        assert!(close(g.point(3).unwrap()[0], 60.0) && close(g.point(3).unwrap()[1], 45.0));
        assert!(close(g.point(2).unwrap()[0], 60.0) && near(g.point(2).unwrap()[1], 0.0));
        assert!(near(g.point(4).unwrap()[0], 0.0) && close(g.point(4).unwrap()[1], 45.0));
        assert_eq!(g.point(1).unwrap().map(|v| v.round()), [0.0, 0.0]);
    }

    #[test]
    fn profiles_find_outlines_and_holes() {
        let mut g = SketchGeometry {
            points: vec![pt(1, 0.0, 0.0), pt(2, 40.0, 0.0), pt(3, 40.0, 30.0), pt(4, 0.0, 30.0), pt(5, 20.0, 15.0), pt(6, 100.0, 0.0)],
            curves: vec![
                line(1, 1, 2),
                line(2, 2, 3),
                line(3, 3, 4),
                line(4, 4, 1),
                Curve { id: 5, construction: false, kind: CurveKind::Circle { center: 5, radius: 5.0 } },
                Curve { id: 6, construction: false, kind: CurveKind::Circle { center: 6, radius: 3.0 } },
                Curve { id: 7, construction: true, kind: CurveKind::Line { a: 1, b: 3 } },
            ],
            constraints: vec![],
        };
        let found = profiles(&g).unwrap();
        assert_eq!(found.len(), 2); // the plate (with its hole) and the separate circle
        let plate = found.iter().find(|p| matches!(p.outer, Loop::Path { .. })).unwrap();
        assert_eq!(plate.holes.len(), 1);
        assert!(found.iter().any(|p| matches!(p.outer, Loop::Circle { radius, .. } if radius == 3.0) && p.holes.is_empty()));

        g.curves.remove(3); // open the rectangle
        assert!(profiles(&g).unwrap_err().contains("open end"));
    }

    #[test]
    fn arcs_close_profiles_and_stay_round() {
        // A slot: two lines joined by two semicircular arcs.
        let mut g = SketchGeometry {
            points: vec![pt(1, 0.0, -5.0), pt(2, 20.0, -5.0), pt(3, 20.0, 5.0), pt(4, 0.0, 5.0), pt(5, 20.0, 0.0), pt(6, 0.0, 0.0)],
            curves: vec![
                line(1, 1, 2),
                Curve { id: 2, construction: false, kind: CurveKind::Arc { center: 5, start: 2, end: 3 } },
                line(3, 3, 4),
                Curve { id: 4, construction: false, kind: CurveKind::Arc { center: 6, start: 4, end: 1 } },
            ],
            constraints: vec![con(1, Radius { circle: 2, value: 6.0 })],
        };
        g.validate().unwrap();
        assert_ne!(solve(&mut g, None).status, Status::OverDefined);
        assert!(near(g.radius(2).unwrap(), 6.0));
        assert!(near(dist(g.point(5).unwrap(), g.point(2).unwrap()), dist(g.point(5).unwrap(), g.point(3).unwrap())));
        let found = profiles(&g).unwrap();
        assert_eq!(found.len(), 1);
        let Loop::Path { segments, .. } = &found[0].outer else { panic!() };
        assert_eq!(segments.iter().filter(|s| matches!(s, Segment::Arc { .. })).count(), 2);
    }

    #[test]
    fn validation_catches_bad_references() {
        let mut g = rough_rectangle();
        g.constraints = vec![con(1, Horizontal { line: 99 })];
        assert!(g.validate().is_err());
        g.constraints = vec![con(1, Tangent { line: 1, circle: 2 })]; // curve 2 is a line
        assert!(g.validate().is_err());
    }
}
