//! Sketch mode: drawing, selecting, constraining and dimensioning on a plane.
//!
//! The session owns a working copy of the sketch. Nothing reaches the model
//! until the sketch is finished, so cancelling is always safe.

use crate::theme;
use crate::viewport::Camera;
use eframe::egui::{self, Align, Align2, Color32, FontId, Layout, Pos2, Rect, Response, RichText, Sense, Stroke};
use egui_phosphor::regular as icon;
use glam::Vec3;
use sprocky_core::sketch::{self, Constraint, ConstraintKind as K, Curve, CurveKind, Id, Point, SketchGeometry, SolveReport, Status, ORIGIN};
use sprocky_core::{Frame, Plane};
use std::f64::consts::TAU;

type V2 = [f64; 2];


#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Tool {
    Select,
    Line,
    Centerline,
    Rectangle,
    CenterRectangle,
    Circle,
    Circle3,
    Arc,
    TangentArc,
    Arc3,
    Polygon,
    Slot,
    Spline,
    Ellipse,
    Fillet,
    Chamfer,
    Trim,
    Dimension,
}

impl Tool {
    /// How many clicks a shape needs before the one that finishes it.
    fn clicks_before_last(self) -> usize {
        match self {
            Tool::Select | Tool::Dimension | Tool::Fillet | Tool::Chamfer | Tool::Trim => 0,
            Tool::Line | Tool::Centerline | Tool::Rectangle | Tool::CenterRectangle | Tool::Circle | Tool::TangentArc | Tool::Polygon => 1,
            Tool::Circle3 | Tool::Arc | Tool::Arc3 | Tool::Slot | Tool::Ellipse => 2,
            // A spline takes as many clicks as you give it; it is finished by hand.
            Tool::Spline => usize::MAX,
        }
    }
    fn draws(self) -> bool {
        !matches!(self, Tool::Select | Tool::Dimension | Tool::Fillet | Tool::Chamfer | Tool::Trim)
    }
    fn chains(self) -> bool {
        matches!(self, Tool::Line | Tool::Centerline)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pick {
    Point(Id),
    Curve(Id),
    Constraint(Id),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Relation {
    Horizontal,
    Vertical,
    Coincident,
    Parallel,
    Perpendicular,
    Equal,
    Tangent,
    Midpoint,
    Symmetric,
    Fix,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PatternKind {
    Linear,
    Circular,
    /// Not a pattern but set up the same way: a copy of the selection a set distance to one side.
    Offset,
}

/// A pattern being set up: copies of the selected curves, shown before they are added.
pub struct Pattern {
    pub kind: PatternKind,
    /// How many in total, counting the original.
    pub count: usize,
    /// Linear: distance between copies, and the direction as an angle from the X axis.
    pub spacing: f64,
    pub angle: f64,
    /// Circular: the angle the copies are spread over.
    pub total: f64,
    source: Vec<Id>,
    center: Anchor,
}

pub struct DimEdit {
    pub constraint: Id,
    pub text: String,
    is_new: bool,
    needs_focus: bool,
}

/// A click of a drawing tool: where it landed, and the existing point it snapped to.
#[derive(Clone, Copy, Debug)]
pub struct Anchor {
    pub id: Option<Id>,
    pub at: V2,
    /// What a new point made at this click is tied to.
    pub on: Attach,
}

/// What a click landed on, when it was not an existing point.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Attach {
    #[default]
    None,
    /// The middle of a line.
    Midpoint(Id),
    /// Somewhere along a line.
    Line(Id),
    /// Somewhere on a circle or arc.
    Circle(Id),
    /// The right, top, left or bottom point (0 to 3) of a circle or arc.
    Quadrant(Id, u8),
    /// A corner, edge midpoint or hole centre of the part: the point is fixed there. Carries what to call it.
    Part(&'static str),
    /// Somewhere along an edge of the part: the point lands on it but is not tied to it.
    PartEdge,
}

/// Where the pointer would land for a drawing tool, and why.
#[derive(Clone, Copy, Debug)]
struct Snap {
    here: Anchor,
    /// A relation the new line would get: level or upright with where it started.
    inferred: Option<Relation>,
    /// Existing points the cursor is lined up with, for the guide lines.
    aligned: [Option<V2>; 2],
}

/// What the dimension tool has picked so far.
#[derive(Clone, Copy, PartialEq, Debug)]
enum DimTarget {
    Point(Id),
    Line(Id),
    Points(Id, Id),
    PointLine(Id, Id),
    Lines(Id, Id),
    Round(Id),
}

enum Drag {
    Point { id: Id, before: SketchGeometry, moved: bool },
    Label { id: Id, before: SketchGeometry, moved: bool },
}

pub struct SketchSession {
    /// The feature being edited, or `None` for a new sketch.
    pub feature_id: Option<String>,
    pub plane: Plane,
    pub frame: Frame,
    /// The plane the sketch was started on, and how far the sketch has been moved off it.
    base: Plane,
    pub offset: f64,
    pub geo: SketchGeometry,
    pub report: SolveReport,
    pub tool: Tool,
    pub selection: Vec<Pick>,
    pub dim_edit: Option<DimEdit>,
    pub polygon_sides: usize,
    pub fillet_radius: f64,
    pub chamfer_distance: f64,
    pub pattern: Option<Pattern>,
    /// Something went wrong that the user should hear about; the app shows and clears it.
    pub message: Option<String>,
    clicks: Vec<Anchor>,
    chain_start: Option<Id>,
    drag: Option<Drag>,
    /// The part's edges flattened onto the sketch plane, and the places on them worth catching.
    part_edges: Vec<[V2; 2]>,
    part_marks: Vec<(V2, &'static str)>,
    /// Where a selection box was started, on screen.
    band: Option<Pos2>,
    dim_target: Option<DimTarget>,
    /// The constraint under the pointer in the side panel, lit up in the view.
    highlight: Option<Id>,
    show_all: bool,
    panel_edit: Option<(Id, SketchGeometry)>,
    undo: Vec<SketchGeometry>,
    redo: Vec<SketchGeometry>,
    labels: Vec<(Id, Rect)>,
}

fn sub(a: V2, b: V2) -> V2 {
    [a[0] - b[0], a[1] - b[1]]
}
fn add(a: V2, b: V2) -> V2 {
    [a[0] + b[0], a[1] + b[1]]
}
fn mul(a: V2, k: f64) -> V2 {
    [a[0] * k, a[1] * k]
}
fn dot(a: V2, b: V2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn cross(a: V2, b: V2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn perp(a: V2) -> V2 {
    [-a[1], a[0]]
}
fn length(a: V2) -> f64 {
    (a[0] * a[0] + a[1] * a[1]).sqrt()
}
fn unit(a: V2) -> V2 {
    let l = length(a);
    if l < 1e-12 {
        [1.0, 0.0]
    } else {
        mul(a, 1.0 / l)
    }
}
fn angle_of(a: V2) -> f64 {
    a[1].atan2(a[0])
}

/// The centre of the circle through three points, if they are not in a line.
fn circumcenter(a: V2, b: V2, c: V2) -> Option<V2> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if d.abs() < 1e-9 {
        return None;
    }
    let (sa, sb, sc) = (dot(a, a), dot(b, b), dot(c, c));
    Some([(sa * (b[1] - c[1]) + sb * (c[1] - a[1]) + sc * (a[1] - b[1])) / d, (sa * (c[0] - b[0]) + sb * (a[0] - c[0]) + sc * (b[0] - a[0])) / d])
}

/// Show a length without noise: up to three decimals, no trailing zeros.
pub fn format_value(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    if s.is_empty() || s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}

/// Read a typed value. Plain arithmetic works, so "25.4*2" or "(60-8)/2" are fine.
pub fn parse_value(text: &str) -> Option<f64> {
    let s: Vec<char> = text.replace(',', ".").chars().filter(|c| !c.is_whitespace()).collect();
    fn expr(s: &[char], i: &mut usize) -> Option<f64> {
        let mut v = term(s, i)?;
        while *i < s.len() && (s[*i] == '+' || s[*i] == '-') {
            let op = s[*i];
            *i += 1;
            let r = term(s, i)?;
            v = if op == '+' { v + r } else { v - r };
        }
        Some(v)
    }
    fn term(s: &[char], i: &mut usize) -> Option<f64> {
        let mut v = factor(s, i)?;
        while *i < s.len() && (s[*i] == '*' || s[*i] == '/') {
            let op = s[*i];
            *i += 1;
            let r = factor(s, i)?;
            v = if op == '*' { v * r } else { v / r };
        }
        Some(v)
    }
    fn factor(s: &[char], i: &mut usize) -> Option<f64> {
        match s.get(*i)? {
            '-' => {
                *i += 1;
                Some(-factor(s, i)?)
            }
            '(' => {
                *i += 1;
                let v = expr(s, i)?;
                (s.get(*i) == Some(&')')).then(|| *i += 1)?;
                Some(v)
            }
            _ => {
                let start = *i;
                while *i < s.len() && (s[*i].is_ascii_digit() || s[*i] == '.') {
                    *i += 1;
                }
                s[start..*i].iter().collect::<String>().parse().ok()
            }
        }
    }
    let mut i = 0;
    let v = expr(&s, &mut i)?;
    (i == s.len() && v.is_finite()).then_some(v)
}

/// The points and curves a constraint refers to.
fn refs(kind: &K) -> (Vec<Id>, Vec<Id>) {
    match kind {
        K::Coincident { a, b } | K::HorizontalPoints { a, b } | K::VerticalPoints { a, b } | K::Distance { a, b, .. } | K::HorizontalDistance { a, b, .. } | K::VerticalDistance { a, b, .. } => (vec![*a, *b], vec![]),
        K::Fixed { point } => (vec![*point], vec![]),
        K::Horizontal { line } | K::Vertical { line } => (vec![], vec![*line]),
        K::Parallel { a, b } | K::Perpendicular { a, b } | K::EqualLength { a, b } | K::EqualRadius { a, b } | K::Angle { a, b, .. } => (vec![], vec![*a, *b]),
        K::PointOnLine { point, line } | K::Midpoint { point, line } | K::PointLineDistance { point, line, .. } => (vec![*point], vec![*line]),
        K::PointOnCircle { point, circle } => (vec![*point], vec![*circle]),
        K::Tangent { line, circle } => (vec![], vec![*line, *circle]),
        K::Symmetric { a, b, line } => (vec![*a, *b], vec![*line]),
        K::Radius { circle, .. } | K::Diameter { circle, .. } => (vec![], vec![*circle]),
    }
}

fn kind_name(kind: &K) -> &'static str {
    match kind {
        K::Coincident { .. } | K::PointOnLine { .. } | K::PointOnCircle { .. } => "Coincident",
        K::Fixed { .. } => "Fixed",
        K::Horizontal { .. } | K::HorizontalPoints { .. } => "Horizontal",
        K::Vertical { .. } | K::VerticalPoints { .. } => "Vertical",
        K::Parallel { .. } => "Parallel",
        K::Perpendicular { .. } => "Perpendicular",
        K::EqualLength { .. } | K::EqualRadius { .. } => "Equal",
        K::Midpoint { .. } => "Midpoint",
        K::Tangent { .. } => "Tangent",
        K::Symmetric { .. } => "Symmetric",
        K::Distance { .. } | K::PointLineDistance { .. } => "Distance",
        K::HorizontalDistance { .. } => "Horizontal distance",
        K::VerticalDistance { .. } => "Vertical distance",
        K::Radius { .. } => "Radius",
        K::Diameter { .. } => "Diameter",
        K::Angle { .. } => "Angle",
    }
}

fn curve_points(kind: &CurveKind) -> Vec<Id> {
    match kind {
        CurveKind::Line { a, b } => vec![*a, *b],
        CurveKind::Circle { center, .. } => vec![*center],
        CurveKind::Arc { center, start, end } => vec![*center, *start, *end],
        CurveKind::Spline { points } => points.clone(),
        CurveKind::Ellipse { center, major, minor } => vec![*center, *major, *minor],
    }
}

/// A smooth curve through the points, as a polyline for drawing and picking.
/// The kernel fits its own curve through the same points; the two agree at
/// the points and differ by a hair between them.
fn spline_outline(points: &[V2], closed: bool) -> Vec<V2> {
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    let get = |i: isize| -> V2 {
        if closed {
            points[i.rem_euclid(n as isize) as usize]
        } else {
            points[i.clamp(0, n as isize - 1) as usize]
        }
    };
    let spans = if closed { n } else { n - 1 };
    let mut out = Vec::with_capacity(spans * 12 + 1);
    for k in 0..spans as isize {
        let (p0, p1, p2, p3) = (get(k - 1), get(k), get(k + 1), get(k + 2));
        for s in 0..12 {
            let t = s as f64 / 12.0;
            let (t2, t3) = (t * t, t * t * t);
            // Catmull-Rom: passes through p1 and p2, leaving each along the line between its neighbours.
            let f = |a: f64, b: f64, c: f64, d: f64| 0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (3.0 * b - a - 3.0 * c + d) * t3);
            out.push([f(p0[0], p1[0], p2[0], p3[0]), f(p0[1], p1[1], p2[1], p3[1])]);
        }
    }
    out.push(get(spans as isize));
    out
}

/// Drop constraints that lost what they referred to, and points nothing uses.
/// A point survives without a curve only while a constraint ties it to
/// something that is still there (the centre of a centre rectangle, say).
fn tidy(g: &mut SketchGeometry) {
    let curves: Vec<Id> = g.curves.iter().map(|c| c.id).collect();
    g.constraints.retain(|c| refs(&c.kind).1.iter().all(|id| curves.contains(id)));
    let on_curve: Vec<Id> = g.curves.iter().flat_map(|c| curve_points(&c.kind)).collect();
    let mut keep = on_curve.clone();
    for c in &g.constraints {
        let (points, curves) = refs(&c.kind);
        if !curves.is_empty() || points.iter().any(|p| on_curve.contains(p)) {
            keep.extend(points);
        }
    }
    g.points.retain(|p| keep.contains(&p.id));
    let points: Vec<Id> = g.points.iter().map(|p| p.id).chain([ORIGIN]).collect();
    g.constraints.retain(|c| refs(&c.kind).0.iter().all(|id| points.contains(id)));
}

fn new_point(g: &mut SketchGeometry, at: V2) -> Id {
    let id = g.next_point_id();
    g.points.push(Point { id, at });
    id
}
fn new_curve(g: &mut SketchGeometry, kind: CurveKind, construction: bool) -> Id {
    let id = g.next_curve_id();
    g.curves.push(Curve { id, construction, kind });
    id
}
fn new_constraint(g: &mut SketchGeometry, kind: K) -> Id {
    let id = g.next_constraint_id();
    g.constraints.push(Constraint { id, kind, label: None });
    id
}
/// The directions of the four quadrant points of a circle: right, top, left, bottom.
const QUADRANTS: [V2; 4] = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]];

/// Keep `point` on the circle and level with (or straight above) its centre, so it stays at that quadrant.
fn tie_to_quadrant(g: &mut SketchGeometry, point: Id, circle: Id, k: u8) {
    let centre = g.curves.iter().find(|c| c.id == circle).and_then(|c| match c.kind {
        CurveKind::Circle { center, .. } | CurveKind::Arc { center, .. } => Some(center),
        _ => None,
    });
    new_constraint(g, K::PointOnCircle { point, circle });
    if let Some(b) = centre {
        new_constraint(g, if k % 2 == 0 { K::HorizontalPoints { a: point, b } } else { K::VerticalPoints { a: point, b } });
    }
}

fn pid(g: &mut SketchGeometry, a: Anchor) -> Id {
    if let Some(id) = a.id {
        return id;
    }
    let point = new_point(g, a.at);
    match a.on {
        Attach::None => {}
        Attach::Midpoint(line) => drop(new_constraint(g, K::Midpoint { point, line })),
        Attach::Line(line) => drop(new_constraint(g, K::PointOnLine { point, line })),
        Attach::Circle(circle) => drop(new_constraint(g, K::PointOnCircle { point, circle })),
        Attach::Quadrant(circle, k) => tie_to_quadrant(g, point, circle, k),
        Attach::Part(_) => drop(new_constraint(g, K::Fixed { point })),
        Attach::PartEdge => {}
    }
    point
}

/// Add what `tool` draws to `g`: `clicks` came first, `last` finishes the shape.
/// Returns the point a chain continues from. `Err("")` means the shape has no
/// size yet; any other error is worth telling the user.
fn build_shape(g: &mut SketchGeometry, tool: Tool, clicks: &[Anchor], last: Anchor, inferred: Option<Relation>, sides: usize) -> Result<Option<Id>, &'static str> {
    const EMPTY: Result<Option<Id>, &'static str> = Err("");
    let first = *clicks.first().ok_or("")?;
    match tool {
        Tool::Select | Tool::Dimension | Tool::Fillet | Tool::Chamfer | Tool::Trim | Tool::Spline => EMPTY,
        Tool::Ellipse => {
            let (c, m) = (first.at, clicks[1].at);
            let axis = unit(sub(m, c));
            let half = cross(axis, sub(last.at, c));
            if length(sub(m, c)) < 1e-9 || half.abs() < 1e-9 {
                return EMPTY;
            }
            let (center, major) = (pid(g, first), pid(g, clicks[1]));
            let minor = new_point(g, add(c, mul(perp(axis), half)));
            new_curve(g, CurveKind::Ellipse { center, major, minor }, false);
            Ok(None)
        }
        Tool::Line | Tool::Centerline => {
            if length(sub(last.at, first.at)) < 1e-9 || (last.id.is_some() && last.id == first.id) {
                return EMPTY;
            }
            let (a, b) = (pid(g, first), pid(g, last));
            let line = new_curve(g, CurveKind::Line { a, b }, tool == Tool::Centerline);
            match inferred {
                Some(Relation::Horizontal) => drop(new_constraint(g, K::Horizontal { line })),
                Some(Relation::Vertical) => drop(new_constraint(g, K::Vertical { line })),
                _ => {}
            }
            Ok(Some(b))
        }
        Tool::Rectangle | Tool::CenterRectangle => {
            let centered = tool == Tool::CenterRectangle;
            // For a centre rectangle the first click is the middle, so the far corner is mirrored through it.
            let far = if centered { sub(mul(first.at, 2.0), last.at) } else { first.at };
            if (last.at[0] - far[0]).abs() < 1e-9 || (last.at[1] - far[1]).abs() < 1e-9 {
                return EMPTY;
            }
            let p1 = if centered { new_point(g, far) } else { pid(g, first) };
            let p2 = new_point(g, [last.at[0], far[1]]);
            let p3 = pid(g, last);
            let p4 = new_point(g, [far[0], last.at[1]]);
            for (i, (a, b)) in [(p1, p2), (p2, p3), (p3, p4), (p4, p1)].into_iter().enumerate() {
                let line = new_curve(g, CurveKind::Line { a, b }, false);
                new_constraint(g, if i % 2 == 0 { K::Horizontal { line } } else { K::Vertical { line } });
            }
            if centered {
                let center = pid(g, first);
                let diagonal = new_curve(g, CurveKind::Line { a: p1, b: p3 }, true);
                new_curve(g, CurveKind::Line { a: p2, b: p4 }, true);
                new_constraint(g, K::Midpoint { point: center, line: diagonal });
            }
            Ok(None)
        }
        Tool::Circle => {
            let radius = length(sub(last.at, first.at));
            if radius < 1e-9 {
                return EMPTY;
            }
            let center = pid(g, first);
            new_curve(g, CurveKind::Circle { center, radius }, false);
            Ok(None)
        }
        Tool::Circle3 => {
            let Some(c) = circumcenter(first.at, clicks[1].at, last.at) else { return EMPTY };
            let center = new_point(g, c);
            new_curve(g, CurveKind::Circle { center, radius: length(sub(first.at, c)) }, false);
            Ok(None)
        }
        Tool::Arc => {
            let (c, s) = (first.at, clicks[1].at);
            let r = length(sub(s, c));
            if r < 1e-9 || length(sub(last.at, c)) < 1e-9 {
                return EMPTY;
            }
            let e = add(c, mul(unit(sub(last.at, c)), r));
            if length(sub(e, s)) < 1e-9 {
                return EMPTY;
            }
            let center = pid(g, first);
            let start = pid(g, clicks[1]);
            let end = last.id.unwrap_or_else(|| new_point(g, e));
            // Arcs run counter-clockwise, so the shorter way round decides which end is which.
            let (start, end) = if cross(sub(s, c), sub(e, c)) > 0.0 { (start, end) } else { (end, start) };
            new_curve(g, CurveKind::Arc { center, start, end }, false);
            Ok(None)
        }
        Tool::Arc3 => {
            let (s, e, via) = (first.at, clicks[1].at, last.at);
            let Some(c) = circumcenter(s, e, via) else { return EMPTY };
            let turn = |p: V2| (angle_of(sub(p, c)) - angle_of(sub(s, c))).rem_euclid(TAU);
            let center = new_point(g, c);
            let (a, b) = (pid(g, first), pid(g, clicks[1]));
            let (start, end) = if turn(via) < turn(e) { (a, b) } else { (b, a) };
            new_curve(g, CurveKind::Arc { center, start, end }, false);
            Ok(None)
        }
        Tool::TangentArc => {
            let from = first.id.ok_or("Start a tangent arc from the end of a line.")?;
            let line = g.curves.iter().find_map(|c| match c.kind {
                CurveKind::Line { a, b } if a == from => Some((c.id, b)),
                CurveKind::Line { a, b } if b == from => Some((c.id, a)),
                _ => None,
            });
            let (line, other) = line.ok_or("Start a tangent arc from the end of a line.")?;
            let p = first.at;
            let d = unit(sub(p, g.point(other).ok_or("")?));
            let w = sub(last.at, p);
            let n = perp(d);
            let denom = 2.0 * dot(n, w);
            if denom.abs() < 1e-9 || length(w) < 1e-9 {
                return EMPTY;
            }
            let center = new_point(g, add(p, mul(n, dot(w, w) / denom)));
            let end = pid(g, last);
            let (start, end) = if cross(d, w) > 0.0 { (from, end) } else { (end, from) };
            let arc = new_curve(g, CurveKind::Arc { center, start, end }, false);
            new_constraint(g, K::Tangent { line, circle: arc });
            Ok(None)
        }
        Tool::Polygon => {
            let r = length(sub(last.at, first.at));
            if r < 1e-9 {
                return EMPTY;
            }
            let sides = sides.clamp(3, 40);
            let center = pid(g, first);
            let ring = new_curve(g, CurveKind::Circle { center, radius: r }, true);
            let a0 = angle_of(sub(last.at, first.at));
            let corners: Vec<Id> = (0..sides)
                .map(|k| {
                    let a = a0 + k as f64 * TAU / sides as f64;
                    if k == 0 {
                        pid(g, last)
                    } else {
                        new_point(g, add(first.at, [r * a.cos(), r * a.sin()]))
                    }
                })
                .collect();
            let mut first_side = None;
            for k in 0..sides {
                let side = new_curve(g, CurveKind::Line { a: corners[k], b: corners[(k + 1) % sides] }, false);
                new_constraint(g, K::PointOnCircle { point: corners[k], circle: ring });
                match first_side {
                    None => first_side = Some(side),
                    Some(f) => drop(new_constraint(g, K::EqualLength { a: f, b: side })),
                }
            }
            Ok(None)
        }
        Tool::Slot => {
            let (a, b) = (first.at, clicks[1].at);
            if length(sub(b, a)) < 1e-9 {
                return EMPTY;
            }
            let d = unit(sub(b, a));
            let n = perp(d);
            let r = dot(sub(last.at, a), n).abs();
            if r < 1e-9 {
                return EMPTY;
            }
            let (ca, cb) = (pid(g, first), pid(g, clicks[1]));
            let a1 = new_point(g, add(a, mul(n, r)));
            let a2 = new_point(g, sub(a, mul(n, r)));
            let b1 = new_point(g, add(b, mul(n, r)));
            let b2 = new_point(g, sub(b, mul(n, r)));
            new_curve(g, CurveKind::Line { a: ca, b: cb }, true);
            let side1 = new_curve(g, CurveKind::Line { a: a1, b: b1 }, false);
            let side2 = new_curve(g, CurveKind::Line { a: a2, b: b2 }, false);
            let cap_a = new_curve(g, CurveKind::Arc { center: ca, start: a1, end: a2 }, false);
            let cap_b = new_curve(g, CurveKind::Arc { center: cb, start: b2, end: b1 }, false);
            for (line, circle) in [(side1, cap_a), (side1, cap_b), (side2, cap_a), (side2, cap_b)] {
                new_constraint(g, K::Tangent { line, circle });
            }
            new_constraint(g, K::EqualRadius { a: cap_a, b: cap_b });
            Ok(None)
        }
    }
}

/// Copies of `source` moved `distance` to their left (negative: to their right),
/// with corners between lines kept sharp. Lines stay parallel to their
/// originals at that distance; circles and arcs keep the same centre.
fn build_offset(g: &mut SketchGeometry, source: &[Id], distance: f64) -> Vec<Id> {
    let ends = |g: &SketchGeometry, id: Id| match g.curve(id).map(|c| c.kind.clone()) {
        Some(CurveKind::Line { a, b }) | Some(CurveKind::Arc { start: a, end: b, .. }) => Some((a, b)),
        _ => None,
    };
    // Give every curve in a chain the same direction of travel, so "left" means the same side all along.
    let mut forward: std::collections::HashMap<Id, bool> = std::collections::HashMap::new();
    for seed in source {
        if forward.contains_key(seed) || ends(g, *seed).is_none() {
            continue;
        }
        forward.insert(*seed, true);
        let mut queue = vec![*seed];
        while let Some(c) = queue.pop() {
            let (Some((a, b)), f) = (ends(g, c), forward[&c]) else { continue };
            let (tail, head) = if f { (a, b) } else { (b, a) };
            for n in source.iter().filter(|n| **n != c) {
                let Some((na, nb)) = ends(g, *n) else { continue };
                let dir = if na == head { Some(true) } else if nb == head { Some(false) } else if nb == tail { Some(true) } else if na == tail { Some(false) } else { None };
                if let (Some(dir), false) = (dir, forward.contains_key(n)) {
                    forward.insert(*n, dir);
                    queue.push(*n);
                }
            }
        }
    }
    // Where an end of a curve lands, and (for lines) the direction of the moved line.
    let moved = |g: &SketchGeometry, id: Id, end: Id| -> Option<(V2, Option<V2>)> {
        let p = g.point(end)?;
        let f = *forward.get(&id)?;
        match g.curve(id)?.kind {
            CurveKind::Line { a, b } => {
                let t = mul(unit(sub(g.point(b)?, g.point(a)?)), if f { 1.0 } else { -1.0 });
                Some((add(p, mul(perp(t), distance)), Some(t)))
            }
            CurveKind::Arc { center, .. } => {
                let c = g.point(center)?;
                let r = length(sub(p, c)) + if f { -distance } else { distance };
                (r > 1e-9).then(|| (add(c, mul(unit(sub(p, c)), r)), None))
            }
            _ => None,
        }
    };
    let mut placed: std::collections::HashMap<(Id, Id), Id> = std::collections::HashMap::new();
    let mut added = vec![];
    for id in source {
        let Some(curve) = g.curve(*id).cloned() else { continue };
        if let CurveKind::Circle { center, radius } = curve.kind {
            if radius + distance > 1e-9 {
                added.push(new_curve(g, CurveKind::Circle { center, radius: radius + distance }, curve.construction));
            }
            continue;
        }
        let Some((a, b)) = ends(g, *id) else { continue };
        let mut new_ends = vec![];
        for end in [a, b] {
            let Some((at, dir)) = moved(g, *id, end) else { break };
            // A neighbour sharing this end: two lines meet where their moved lines cross.
            let neighbour = source.iter().copied().find(|n| n != id && ends(g, *n).is_some_and(|(na, nb)| na == end || nb == end));
            let shared = neighbour.and_then(|n| placed.get(&(n, end)).copied());
            let point = match (shared, neighbour.and_then(|n| moved(g, n, end))) {
                (Some(existing), Some((other, other_dir))) => match (dir, other_dir) {
                    (Some(_), Some(_)) => Some(existing),
                    _ if length(sub(other, at)) < 1e-6 => Some(existing),
                    _ => None,
                },
                (None, Some((other, Some(t2)))) if dir.is_some_and(|t1| cross(t1, t2).abs() > 1e-9) => {
                    let t1 = dir.expect("checked");
                    Some(new_point(g, add(at, mul(t1, cross(sub(other, at), t2) / cross(t1, t2)))))
                }
                _ => None,
            };
            let point = point.unwrap_or_else(|| new_point(g, at));
            placed.insert((*id, end), point);
            new_ends.push(point);
        }
        let [na, nb] = new_ends[..] else { continue };
        match curve.kind {
            CurveKind::Line { .. } => {
                let copy = new_curve(g, CurveKind::Line { a: na, b: nb }, curve.construction);
                new_constraint(g, K::Parallel { a: *id, b: copy });
                new_constraint(g, K::PointLineDistance { point: na, line: *id, value: distance.abs() });
                added.push(copy);
            }
            CurveKind::Arc { center, .. } => added.push(new_curve(g, CurveKind::Arc { center, start: na, end: nb }, curve.construction)),
            _ => {}
        }
    }
    added
}

/// Add the copies a pattern asks for and return the new curves. Each copy is
/// tied to its original: same sizes, and for a linear pattern the same
/// directions, so editing the original reshapes them all. Where the copies
/// sit is left free, to be dimensioned like any other geometry.
fn build_pattern(g: &mut SketchGeometry, pattern: &Pattern) -> Vec<Id> {
    if pattern.kind == PatternKind::Offset {
        return build_offset(g, &pattern.source, pattern.spacing);
    }
    let existing = g.constraints.clone();
    let mut added = vec![];
    let source_points: Vec<Id> = pattern.source.iter().filter_map(|id| g.curve(*id)).flat_map(|c| curve_points(&c.kind)).collect();
    for k in 1..pattern.count.max(1) {
        let place = |p: V2| -> V2 {
            match pattern.kind {
                PatternKind::Linear => {
                    let a = pattern.angle.to_radians();
                    add(p, mul([a.cos(), a.sin()], pattern.spacing * k as f64))
                }
                PatternKind::Offset => p,
                PatternKind::Circular => {
                    // A full turn is shared out evenly; a part turn has a copy at each end.
                    let step = if pattern.total >= 360.0 - 1e-9 { 360.0 / pattern.count as f64 } else { pattern.total / (pattern.count as f64 - 1.0).max(1.0) };
                    let (s, c) = (step * k as f64).to_radians().sin_cos();
                    let v = sub(p, pattern.center.at);
                    add(pattern.center.at, [v[0] * c - v[1] * s, v[0] * s + v[1] * c])
                }
            }
        };
        let mut points: std::collections::HashMap<Id, Id> = std::collections::HashMap::new();
        let mut curves: std::collections::HashMap<Id, Id> = std::collections::HashMap::new();
        for source in &pattern.source {
            let Some(curve) = g.curve(*source).cloned() else { continue };
            let mut image = |g: &mut SketchGeometry, id: Id| -> Id {
                *points.entry(id).or_insert_with(|| {
                    let at = g.point(id).unwrap_or([0.0, 0.0]);
                    let moved = place(at);
                    if length(sub(moved, at)) < 1e-9 {
                        id // the centre of a circular pattern stays put
                    } else {
                        new_point(g, moved)
                    }
                })
            };
            let kind = match curve.kind {
                CurveKind::Line { a, b } => CurveKind::Line { a: image(g, a), b: image(g, b) },
                CurveKind::Circle { center, radius } => CurveKind::Circle { center: image(g, center), radius },
                CurveKind::Arc { center, start, end } => CurveKind::Arc { center: image(g, center), start: image(g, start), end: image(g, end) },
                CurveKind::Spline { ref points } => CurveKind::Spline { points: points.iter().map(|p| image(g, *p)).collect() },
                CurveKind::Ellipse { center, major, minor } => CurveKind::Ellipse { center: image(g, center), major: image(g, major), minor: image(g, minor) },
            };
            let is_line = matches!(kind, CurveKind::Line { .. });
            let copy = new_curve(g, kind, curve.construction);
            curves.insert(*source, copy);
            if is_line {
                new_constraint(g, K::EqualLength { a: *source, b: copy });
                if pattern.kind == PatternKind::Linear {
                    new_constraint(g, K::Parallel { a: *source, b: copy });
                }
            } else {
                new_constraint(g, K::EqualRadius { a: *source, b: copy });
            }
            added.push(copy);
        }
        // A turned copy cannot keep "horizontal" or "vertical", but relations
        // inside the group that do not depend on direction carry over.
        if pattern.kind == PatternKind::Circular {
            for c in &existing {
                let (p, cv) = refs(&c.kind);
                if !p.iter().all(|id| source_points.contains(id)) || !cv.iter().all(|id| pattern.source.contains(id)) {
                    continue;
                }
                let (pm, cm) = (|id: &Id| points.get(id).copied().unwrap_or(*id), |id: &Id| curves.get(id).copied().unwrap_or(*id));
                let copy = match &c.kind {
                    K::Parallel { a, b } => K::Parallel { a: cm(a), b: cm(b) },
                    K::Perpendicular { a, b } => K::Perpendicular { a: cm(a), b: cm(b) },
                    K::Tangent { line, circle } => K::Tangent { line: cm(line), circle: cm(circle) },
                    K::PointOnLine { point, line } => K::PointOnLine { point: pm(point), line: cm(line) },
                    K::PointOnCircle { point, circle } => K::PointOnCircle { point: pm(point), circle: cm(circle) },
                    K::Midpoint { point, line } => K::Midpoint { point: pm(point), line: cm(line) },
                    K::Coincident { a, b } => K::Coincident { a: pm(a), b: pm(b) },
                    _ => continue,
                };
                new_constraint(g, copy);
            }
        }
    }
    added
}

impl SketchSession {
    pub fn new(feature_id: Option<String>, plane: Plane, geo: SketchGeometry) -> Result<Self, String> {
        let frame = plane.frame().map_err(|e| e.message)?;
        geo.validate()?;
        let (base, offset) = match &plane {
            Plane::Offset { plane, distance } => ((**plane).clone(), *distance),
            other => (other.clone(), 0.0),
        };
        let mut session = Self {
            feature_id,
            plane,
            frame,
            base,
            offset,
            geo,
            report: SolveReport { status: Status::UnderDefined, dof: 0, redundant: 0, free_points: vec![], free_circles: vec![] },
            tool: Tool::Line,
            selection: vec![],
            dim_edit: None,
            polygon_sides: 6,
            fillet_radius: 5.0,
            chamfer_distance: 3.0,
            pattern: None,
            message: None,
            clicks: vec![],
            chain_start: None,
            drag: None,
            part_edges: vec![],
            part_marks: vec![],
            band: None,
            dim_target: None,
            highlight: None,
            show_all: false,
            panel_edit: None,
            undo: vec![],
            redo: vec![],
            labels: vec![],
        };
        session.resolve();
        if !session.geo.curves.is_empty() {
            session.tool = Tool::Select;
        }
        Ok(session)
    }

    /// Give the sketch the edges of the part to snap to. Each edge is a run of
    /// straight pieces in model space; they are flattened onto the sketch plane.
    /// Corners, the middles of straight edges and the centres of round ones are
    /// worth catching exactly; anywhere else along an edge can be landed on.
    pub fn set_part_edges(&mut self, edges: &[Vec<(Vec3, Vec3)>]) {
        let f = &self.frame;
        let flat = |p: Vec3| -> V2 {
            let d = [p.x as f64 - f.origin[0], p.y as f64 - f.origin[1], p.z as f64 - f.origin[2]];
            let along = |axis: [f64; 3]| d[0] * axis[0] + d[1] * axis[1] + d[2] * axis[2];
            [along(f.x), along(f.y)]
        };
        self.part_edges.clear();
        self.part_marks.clear();
        let mark = |marks: &mut Vec<(V2, &'static str)>, at: V2, what: &'static str| {
            if !marks.iter().any(|(m, _)| length(sub(*m, at)) < 1e-6) {
                marks.push((at, what));
            }
        };
        for edge in edges {
            let pieces: Vec<[V2; 2]> = edge.iter().map(|(a, b)| [flat(*a), flat(*b)]).filter(|[a, b]| length(sub(*b, *a)) > 1e-9).collect();
            let (Some(first), Some(last)) = (pieces.first(), pieces.last()) else { continue };
            let closed = length(sub(last[1], first[0])) < 1e-4;
            if !closed {
                mark(&mut self.part_marks, first[0], "Corner");
                mark(&mut self.part_marks, last[1], "Corner");
            }
            if pieces.len() == 1 {
                mark(&mut self.part_marks, mul(add(first[0], first[1]), 0.5), "Edge midpoint");
            } else if pieces.len() >= 4 {
                // Round if every point is the same distance from the centre through three of them.
                let through = [first[0], pieces[pieces.len() / 3][1], pieces[2 * pieces.len() / 3][1]];
                if let Some(c) = circumcenter(through[0], through[1], through[2]) {
                    let r = length(sub(first[0], c));
                    if pieces.iter().all(|p| (length(sub(p[1], c)) - r).abs() < r * 2e-3 + 1e-6) {
                        mark(&mut self.part_marks, c, "Centre");
                        // Its right, top, left and bottom points, where the edge really passes through them.
                        for d in QUADRANTS {
                            let at = add(c, mul(d, r));
                            let on_edge = pieces.iter().any(|[a, b]| {
                                let along = sub(*b, *a);
                                let t = (dot(sub(at, *a), along) / dot(along, along).max(1e-18)).clamp(0.0, 1.0);
                                length(sub(at, add(*a, mul(along, t)))) < r * 0.02
                            });
                            if on_edge {
                                mark(&mut self.part_marks, at, "Quadrant");
                            }
                        }
                    }
                }
            }
            self.part_edges.extend(pieces);
        }
    }

    /// How many of each kind of catch point the part offers (for checking).
    pub fn part_summary(&self) -> String {
        let count = |what: &str| self.part_marks.iter().filter(|m| m.1 == what).count();
        format!("{} corners, {} edge midpoints, {} centres, {} quadrants, {} edge pieces", count("Corner"), count("Edge midpoint"), count("Centre"), count("Quadrant"), self.part_edges.len())
    }

    /// Move the sketch plane `distance` off the plane or face it was started on, along its normal.
    pub fn set_offset(&mut self, distance: f64) {
        let plane = if distance.abs() < 1e-9 { self.base.clone() } else { Plane::Offset { plane: Box::new(self.base.clone()), distance } };
        if let Ok(frame) = plane.frame() {
            self.plane = plane;
            self.frame = frame;
            self.offset = distance;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.geo.curves.is_empty()
    }

    /// The finished geometry, with leftovers removed.
    pub fn finished_geometry(&self) -> SketchGeometry {
        let mut g = self.geo.clone();
        tidy(&mut g);
        g
    }

    /// A sphere around the sketch in model space, for framing the camera.
    pub fn bounds(&self) -> (Vec3, f32) {
        let (mut lo, mut hi) = ([0.0f64; 2], [0.0f64; 2]);
        let mut grow = |p: V2| {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        };
        for p in &self.geo.points {
            grow(p.at);
        }
        for c in &self.geo.curves {
            for p in curve_outline(&self.geo, &c.kind) {
                grow(p);
            }
        }
        let center = self.to_world([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0]);
        let radius = (length(sub(hi, lo)) / 2.0).max(40.0);
        (center, radius as f32)
    }

    pub fn status_text(&self) -> (String, Color32) {
        match self.report.status {
            _ if self.is_empty() => ("Empty sketch".into(), theme::muted()),
            Status::FullyDefined => ("Fully defined".into(), theme::good()),
            Status::UnderDefined => (format!("Under defined · {} free", self.report.dof), theme::accent()),
            Status::OverDefined => ("Over defined".into(), theme::bad()),
        }
    }

    pub fn hint(&self) -> &'static str {
        if self.dim_edit.is_some() {
            return "Type a value or a sum such as 60/2, then press Enter. Esc cancels.";
        }
        if self.pattern.is_some() {
            return "Set it up in the panel on the right. Enter adds it to the sketch, Esc cancels.";
        }
        match (self.tool, self.clicks.len()) {
            (Tool::Select, _) => "Click to select, drag a point or a dimension to move it, drag across empty space to select a group. Shift adds.",
            (Tool::Line, 0) => "Click to start a line.",
            (Tool::Centerline, 0) => "Click to start a centerline. Centerlines guide the sketch and are never extruded.",
            (Tool::Line | Tool::Centerline, _) => "Click the next point. Double-click or Esc ends the chain.",
            (Tool::Rectangle, 0) => "Click the first corner.",
            (Tool::Rectangle, _) => "Click the opposite corner.",
            (Tool::CenterRectangle, 0) => "Click the centre of the rectangle.",
            (Tool::CenterRectangle, _) => "Click a corner.",
            (Tool::Circle, 0) => "Click the centre.",
            (Tool::Circle, _) => "Click to set the radius.",
            (Tool::Circle3, 0) => "Click a first point on the circle.",
            (Tool::Circle3, 1) => "Click a second point on the circle.",
            (Tool::Circle3, _) => "Click a third point on the circle.",
            (Tool::Arc, 0) => "Click the centre of the arc.",
            (Tool::Arc, 1) => "Click where the arc starts.",
            (Tool::Arc, _) => "Click where the arc ends.",
            (Tool::TangentArc, 0) => "Click the end of a line to continue from.",
            (Tool::TangentArc, _) => "Click where the arc ends.",
            (Tool::Arc3, 0) => "Click where the arc starts.",
            (Tool::Arc3, 1) => "Click where the arc ends.",
            (Tool::Arc3, _) => "Click a point the arc passes through.",
            (Tool::Polygon, 0) => "Click the centre. The number of sides is in the panel on the right.",
            (Tool::Polygon, _) => "Click a corner.",
            (Tool::Slot, 0) => "Click the centre of one end.",
            (Tool::Slot, 1) => "Click the centre of the other end.",
            (Tool::Slot, _) => "Click to set the width.",
            (Tool::Spline, 0) => "Click the points the curve should pass through.",
            (Tool::Spline, _) => "Click the next point. Double-click or right-click to finish; click the first point to close the curve.",
            (Tool::Ellipse, 0) => "Click the centre of the ellipse.",
            (Tool::Ellipse, 1) => "Click the end of one axis.",
            (Tool::Ellipse, _) => "Click to set the other axis.",
            (Tool::Fillet, _) => "Click a corner where two lines meet. The radius is in the panel on the right.",
            (Tool::Chamfer, _) => "Click a corner where two lines meet. The distance is in the panel on the right.",
            (Tool::Trim, _) => "Click the piece of a line, arc or circle to cut away, up to where it crosses other geometry.",
            (Tool::Dimension, _) => match self.dim_target {
                None => "Click a line, circle or arc to dimension it, or a point to measure from.",
                Some(DimTarget::Point(_)) => "Click a second point, or a line to measure to.",
                Some(DimTarget::Line(_)) => "Move the pointer to place the dimension, then click. Click a second line for an angle.",
                Some(_) => "Move the pointer to place the dimension, then click.",
            },
        }
    }

    pub fn set_tool(&mut self, tool: Tool) {
        self.tool = tool;
        self.pattern = None;
        self.clicks.clear();
        self.chain_start = None;
        self.dim_target = None;
        self.cancel_dim_edit();
        if tool != Tool::Select {
            self.selection.clear();
        }
    }

    /// Esc: back out one step. Returns false when there was nothing left to back out of.
    pub fn escape(&mut self) -> bool {
        if self.dim_edit.is_some() {
            self.cancel_dim_edit();
        } else if self.pattern.is_some() {
            self.pattern = None;
        } else if !self.clicks.is_empty() || self.dim_target.is_some() {
            self.clicks.clear();
            self.chain_start = None;
            self.dim_target = None;
        } else if self.tool != Tool::Select {
            self.tool = Tool::Select;
        } else if !self.selection.is_empty() {
            self.selection.clear();
        } else {
            return false;
        }
        true
    }

    fn resolve(&mut self) {
        self.report = sketch::solve(&mut self.geo, None);
    }

    /// Keep a change if the sketch still solves; otherwise put everything back and say why.
    fn commit(&mut self, before: SketchGeometry, problem: &str) -> bool {
        self.flush_panel_edit();
        if self.geo.validate().is_err() {
            self.geo = before;
            self.resolve();
            return false;
        }
        self.resolve();
        if self.report.status == Status::OverDefined {
            self.geo = before;
            self.resolve();
            if !problem.is_empty() {
                self.message = Some(problem.into());
            }
            return false;
        }
        self.undo.push(before);
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.redo.clear();
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.panel_edit.is_some()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn undo(&mut self) {
        self.flush_panel_edit();
        if let Some(g) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.geo, g));
            self.after_history();
        }
    }
    pub fn redo(&mut self) {
        self.flush_panel_edit();
        if let Some(g) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.geo, g));
            self.after_history();
        }
    }
    fn after_history(&mut self) {
        self.clicks.clear();
        self.chain_start = None;
        self.dim_target = None;
        self.dim_edit = None;
        self.selection.clear();
        self.resolve();
    }

    pub fn delete_selection(&mut self) {
        if self.selection.is_empty() {
            return;
        }
        let before = self.geo.clone();
        for pick in std::mem::take(&mut self.selection) {
            match pick {
                Pick::Curve(id) => self.geo.curves.retain(|c| c.id != id),
                Pick::Constraint(id) => self.geo.constraints.retain(|c| c.id != id),
                Pick::Point(id) => {
                    self.geo.curves.retain(|c| !curve_points(&c.kind).contains(&id));
                    self.geo.constraints.retain(|c| !refs(&c.kind).0.contains(&id));
                }
            }
        }
        tidy(&mut self.geo);
        self.commit(before, "");
    }

    fn delete_constraint(&mut self, id: Id) {
        let before = self.geo.clone();
        self.geo.constraints.retain(|c| c.id != id);
        self.selection.retain(|p| *p != Pick::Constraint(id));
        tidy(&mut self.geo);
        self.commit(before, "");
    }

    pub fn toggle_construction(&mut self) {
        let before = self.geo.clone();
        for pick in &self.selection {
            if let Pick::Curve(id) = pick {
                if let Some(c) = self.geo.curves.iter_mut().find(|c| c.id == *id) {
                    c.construction = !c.construction;
                }
            }
        }
        self.commit(before, "");
    }
    pub fn has_curve_selected(&self) -> bool {
        self.selection.iter().any(|p| matches!(p, Pick::Curve(_)))
    }

    /// (lines, circles and arcs, points) in the selection.
    fn selected_kinds(&self) -> (Vec<Id>, Vec<Id>, Vec<Id>) {
        let (mut lines, mut rounds, mut points) = (vec![], vec![], vec![]);
        for pick in &self.selection {
            match pick {
                Pick::Point(id) => points.push(*id),
                Pick::Curve(id) => match self.geo.curve(*id).map(|c| &c.kind) {
                    Some(CurveKind::Line { .. }) => lines.push(*id),
                    Some(CurveKind::Circle { .. } | CurveKind::Arc { .. }) => rounds.push(*id),
                    Some(_) => {}
                    None => {}
                },
                Pick::Constraint(_) => {}
            }
        }
        (lines, rounds, points)
    }

    /// The constraints a relation would add for the current selection; empty if it does not apply.
    fn relation_kinds(&self, relation: Relation) -> Vec<K> {
        let (l, r, p) = self.selected_kinds();
        let n = (l.len(), r.len(), p.len());
        match relation {
            Relation::Horizontal if n.0 >= 1 && n.1 == 0 && n.2 == 0 => l.iter().map(|line| K::Horizontal { line: *line }).collect(),
            Relation::Horizontal if n == (0, 0, 2) => vec![K::HorizontalPoints { a: p[0], b: p[1] }],
            Relation::Vertical if n.0 >= 1 && n.1 == 0 && n.2 == 0 => l.iter().map(|line| K::Vertical { line: *line }).collect(),
            Relation::Vertical if n == (0, 0, 2) => vec![K::VerticalPoints { a: p[0], b: p[1] }],
            Relation::Coincident if n == (0, 0, 2) => vec![K::Coincident { a: p[0], b: p[1] }],
            Relation::Coincident if n == (1, 0, 1) => vec![K::PointOnLine { point: p[0], line: l[0] }],
            Relation::Coincident if n == (0, 1, 1) => vec![K::PointOnCircle { point: p[0], circle: r[0] }],
            Relation::Parallel if n == (2, 0, 0) => vec![K::Parallel { a: l[0], b: l[1] }],
            Relation::Perpendicular if n == (2, 0, 0) => vec![K::Perpendicular { a: l[0], b: l[1] }],
            Relation::Equal if n.0 >= 2 && n.1 == 0 && n.2 == 0 => l[1..].iter().map(|b| K::EqualLength { a: l[0], b: *b }).collect(),
            Relation::Equal if n.0 == 0 && n.1 >= 2 && n.2 == 0 => r[1..].iter().map(|b| K::EqualRadius { a: r[0], b: *b }).collect(),
            Relation::Tangent if n == (1, 1, 0) => vec![K::Tangent { line: l[0], circle: r[0] }],
            Relation::Midpoint if n == (1, 0, 1) => vec![K::Midpoint { point: p[0], line: l[0] }],
            Relation::Symmetric if n == (1, 0, 2) => vec![K::Symmetric { a: p[0], b: p[1], line: l[0] }],
            Relation::Fix if n.0 == 0 && n.1 == 0 && n.2 >= 1 => p.iter().filter(|id| **id != ORIGIN).map(|point| K::Fixed { point: *point }).collect(),
            _ => vec![],
        }
    }
    pub fn can_relate(&self, relation: Relation) -> bool {
        !self.relation_kinds(relation).is_empty()
    }
    pub fn relate(&mut self, relation: Relation) {
        let kinds = self.relation_kinds(relation);
        if kinds.is_empty() {
            return;
        }
        let before = self.geo.clone();
        let redundant = self.report.redundant;
        for kind in kinds {
            new_constraint(&mut self.geo, kind);
        }
        if self.commit(before, "That relation conflicts with the ones already there, so it was not added.") {
            if self.report.redundant > redundant {
                self.undo();
                self.redo.clear();
                self.message = Some("That is already true, so there was nothing to add.".into());
                return;
            }
            self.selection.clear();
        }
    }

    // --- geometry helpers ---------------------------------------------------

    pub fn to_world(&self, p: V2) -> Vec3 {
        let w = self.frame.to_3d(p);
        Vec3::new(w[0] as f32, w[1] as f32, w[2] as f32)
    }
    fn to_screen(&self, p: V2, camera: &Camera, rect: Rect) -> Option<Pos2> {
        camera.project(self.to_world(p), rect)
    }
    fn from_screen(&self, pos: Pos2, camera: &Camera, rect: Rect) -> Option<V2> {
        let (origin, dir) = camera.ray(pos, rect);
        let f = &self.frame;
        let v = |a: [f64; 3]| Vec3::new(a[0] as f32, a[1] as f32, a[2] as f32);
        let (o, n) = (v(f.origin), v(f.normal));
        let denom = dir.dot(n);
        if denom.abs() < 1e-6 {
            return None;
        }
        let hit = origin + dir * ((o - origin).dot(n) / denom);
        Some([(hit - o).dot(v(f.x)) as f64, (hit - o).dot(v(f.y)) as f64])
    }

    fn outline(&self, kind: &CurveKind) -> Vec<V2> {
        curve_outline(&self.geo, kind)
    }

    fn line_ends(&self, line: Id) -> Option<(V2, V2)> {
        let CurveKind::Line { a, b } = self.geo.curve(line)?.kind else { return None };
        Some((self.geo.point(a)?, self.geo.point(b)?))
    }

    fn name_of(&self, pick: Pick) -> String {
        match pick {
            Pick::Point(ORIGIN) => "Origin".into(),
            Pick::Point(id) => format!("Point {id}"),
            Pick::Curve(id) => match self.geo.curve(id).map(|c| &c.kind) {
                Some(CurveKind::Line { .. }) => format!("Line {id}"),
                Some(CurveKind::Circle { .. }) => format!("Circle {id}"),
                Some(CurveKind::Arc { .. }) => format!("Arc {id}"),
                Some(CurveKind::Spline { .. }) => format!("Spline {id}"),
                Some(CurveKind::Ellipse { .. }) => format!("Ellipse {id}"),
                None => format!("Curve {id}"),
            },
            Pick::Constraint(id) => format!("Relation {id}"),
        }
    }
}

/// A curve as a polyline in sketch coordinates.
pub fn curve_outline(g: &SketchGeometry, kind: &CurveKind) -> Vec<V2> {
    match kind {
        CurveKind::Spline { points } => {
            let closed = points.len() > 2 && points.first() == points.last();
            let through: Vec<V2> = points[..points.len() - closed as usize].iter().filter_map(|p| g.point(*p)).collect();
            spline_outline(&through, closed)
        }
        CurveKind::Ellipse { center, major, minor } => match (g.point(*center), g.point(*major), g.point(*minor)) {
            (Some(c), Some(a), Some(b)) => {
                let mut outline = sketch::ellipse_outline(c, a, b, 72);
                outline.push(outline[0]);
                outline
            }
            _ => vec![],
        },
        CurveKind::Line { a, b } => g.point(*a).zip(g.point(*b)).map(|(a, b)| vec![a, b]).unwrap_or_default(),
        CurveKind::Circle { center, radius } => g.point(*center).map(|c| (0..=72).map(|k| (k as f64 / 72.0 * TAU).sin_cos()).map(|(s, co)| [c[0] + radius * co, c[1] + radius * s]).collect()).unwrap_or_default(),
        CurveKind::Arc { center, start, end } => {
            let (Some(c), Some(s), Some(e)) = (g.point(*center), g.point(*start), g.point(*end)) else { return vec![] };
            let a0 = angle_of(sub(s, c));
            let mut a1 = angle_of(sub(e, c));
            if a1 <= a0 {
                a1 += TAU;
            }
            let r = length(sub(s, c));
            (0..=48).map(|k| a0 + (a1 - a0) * k as f64 / 48.0).map(|a| [c[0] + r * a.cos(), c[1] + r * a.sin()]).collect()
        }
    }
}

fn distance_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() < 1e-6 { 0.0 } else { ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0) };
    (a + ab * t).distance(p)
}

impl SketchSession {
    fn curve_is_free(&self, curve: &Curve) -> bool {
        curve_points(&curve.kind).iter().any(|p| self.report.free_points.contains(p)) || self.report.free_circles.contains(&curve.id)
    }

    fn hit_test(&self, pos: Pos2, camera: &Camera, rect: Rect) -> Option<Pick> {
        if let Some((id, _)) = self.labels.iter().find(|(_, r)| r.contains(pos)) {
            return Some(Pick::Constraint(*id));
        }
        let mut best: Option<(f32, Pick)> = None;
        for (id, at) in self.geo.points.iter().map(|p| (p.id, p.at)).chain([(ORIGIN, [0.0, 0.0])]) {
            if let Some(s) = self.to_screen(at, camera, rect) {
                let d = s.distance(pos);
                if d < 8.0 && best.is_none_or(|(b, _)| d < b) {
                    best = Some((d, Pick::Point(id)));
                }
            }
        }
        if best.is_some() {
            return best.map(|b| b.1);
        }
        for curve in &self.geo.curves {
            let pts: Vec<Pos2> = self.outline(&curve.kind).iter().filter_map(|p| self.to_screen(*p, camera, rect)).collect();
            for seg in pts.windows(2) {
                let d = distance_to_segment(pos, seg[0], seg[1]);
                if d < 6.0 && best.is_none_or(|(b, _)| d < b) {
                    best = Some((d, Pick::Curve(curve.id)));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// What lies under `pos` that a point could be tied to: an existing point,
    /// the middle of a line, or a place along a line, circle or arc. Points in
    /// `skip` and curves in `skip_curves` are ignored (the thing being dragged).
    /// The right, top, left and bottom points of a circle; for an arc, those that lie on the drawn part.
    fn quadrants(&self, curve: Id) -> Vec<(u8, V2)> {
        let Some(kind) = self.geo.curves.iter().find(|c| c.id == curve).map(|c| c.kind.clone()) else { return vec![] };
        let (CurveKind::Circle { center, .. } | CurveKind::Arc { center, .. }) = kind else { return vec![] };
        let (Some(c), Some(r)) = (self.geo.point(center), self.geo.radius(curve)) else { return vec![] };
        let mut found = vec![];
        for (k, d) in QUADRANTS.iter().enumerate() {
            let at = add(c, mul(*d, r));
            if let CurveKind::Arc { start, end, .. } = kind {
                let (Some(s), Some(e)) = (self.geo.point(start), self.geo.point(end)) else { continue };
                let turn = |p: V2| (angle_of(sub(p, c)) - angle_of(sub(s, c))).rem_euclid(TAU);
                if turn(at) > turn(e) {
                    continue;
                }
            }
            found.push((k as u8, at));
        }
        found
    }

    fn attach_at(&self, pos: Pos2, camera: &Camera, rect: Rect, skip: &[Id], skip_curves: &[Id]) -> Option<Anchor> {
        let near = |at: V2, reach: f32| self.to_screen(at, camera, rect).is_some_and(|s| s.distance(pos) < reach);
        for (id, at) in self.geo.points.iter().map(|p| (p.id, p.at)).chain([(ORIGIN, [0.0, 0.0])]) {
            if !skip.contains(&id) && near(at, 9.0) {
                return Some(Anchor { id: Some(id), at, on: Attach::None });
            }
        }
        let curves = || self.geo.curves.iter().filter(|c| !skip_curves.contains(&c.id));
        for curve in curves() {
            if let Some((a, b)) = self.line_ends(curve.id) {
                let mid = mul(add(a, b), 0.5);
                if near(mid, 9.0) {
                    return Some(Anchor { id: None, at: mid, on: Attach::Midpoint(curve.id) });
                }
            }
        }
        for curve in curves() {
            for (k, at) in self.quadrants(curve.id) {
                if near(at, 9.0) {
                    return Some(Anchor { id: None, at, on: Attach::Quadrant(curve.id, k) });
                }
            }
        }
        for (at, what) in &self.part_marks {
            if near(*at, 9.0) {
                return Some(Anchor { id: None, at: *at, on: Attach::Part(what) });
            }
        }
        let cursor = self.from_screen(pos, camera, rect)?;
        let mut best: Option<(f32, Anchor)> = None;
        for curve in curves() {
            let (at, on) = match curve.kind {
                CurveKind::Line { .. } => {
                    let (a, b) = self.line_ends(curve.id)?;
                    let d = sub(b, a);
                    let t = (dot(sub(cursor, a), d) / dot(d, d).max(1e-12)).clamp(0.0, 1.0);
                    (add(a, mul(d, t)), Attach::Line(curve.id))
                }
                CurveKind::Circle { center, .. } | CurveKind::Arc { center, .. } => {
                    let (c, r) = (self.geo.point(center)?, self.geo.radius(curve.id)?);
                    if length(sub(cursor, c)) < 1e-9 {
                        continue;
                    }
                    let at = add(c, mul(unit(sub(cursor, c)), r));
                    // On an arc, only the part that is actually drawn counts.
                    if let CurveKind::Arc { start, end, .. } = curve.kind {
                        let turn = |p: V2| (angle_of(sub(p, c)) - angle_of(sub(self.geo.point(start).unwrap_or(c), c))).rem_euclid(TAU);
                        if turn(at) > turn(self.geo.point(end)?) {
                            continue;
                        }
                    }
                    (at, Attach::Circle(curve.id))
                }
                _ => continue,
            };
            let Some(s) = self.to_screen(at, camera, rect) else { continue };
            let gap = s.distance(pos);
            if gap < 6.0 && best.is_none_or(|(b, _)| gap < b) {
                best = Some((gap, Anchor { id: None, at, on }));
            }
        }
        // Nothing in the sketch here: an edge of the part, if one is under the pointer.
        if best.is_none() {
            for [a, b] in &self.part_edges {
                let d = sub(*b, *a);
                let t = (dot(sub(cursor, *a), d) / dot(d, d).max(1e-18)).clamp(0.0, 1.0);
                let at = add(*a, mul(d, t));
                let Some(s) = self.to_screen(at, camera, rect) else { continue };
                let gap = s.distance(pos);
                if gap < 6.0 && best.is_none_or(|(g, _)| gap < g) {
                    best = Some((gap, Anchor { id: None, at, on: Attach::PartEdge }));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Where a click lands for a drawing tool. In order: an existing point,
    /// the middle of a line, a place on a curve; otherwise the cursor, pulled
    /// level or upright with the last click, or into line with nearby points.
    fn snap(&self, pos: Pos2, camera: &Camera, rect: Rect) -> Option<Snap> {
        if let Some(here) = self.attach_at(pos, camera, rect, &[], &[]) {
            return Some(Snap { here, inferred: None, aligned: [None, None] });
        }
        let mut at = self.from_screen(pos, camera, rect)?;
        let mut inferred = None;
        let mut aligned = [None, None];
        if let (true, Some(anchor)) = (self.tool.chains(), self.clicks.last()) {
            if let Some(a) = self.to_screen(anchor.at, camera, rect) {
                let (dx, dy) = ((pos.x - a.x).abs(), (pos.y - a.y).abs());
                if dy < 7.0 && dx > 14.0 {
                    at[1] = anchor.at[1];
                    inferred = Some(Relation::Horizontal);
                } else if dx < 7.0 && dy > 14.0 {
                    at[0] = anchor.at[0];
                    inferred = Some(Relation::Vertical);
                }
            }
        }
        // Line up with other points: level with one, or straight above or below one.
        for axis in 0..2 {
            if (axis == 1 && inferred == Some(Relation::Horizontal)) || (axis == 0 && inferred == Some(Relation::Vertical)) {
                continue;
            }
            let mut best: Option<(f32, V2)> = None;
            for other in self.geo.points.iter().map(|p| p.at).chain([[0.0, 0.0]]) {
                let Some(s) = self.to_screen(other, camera, rect) else { continue };
                let (off, along) = if axis == 0 { ((s.x - pos.x).abs(), (s.y - pos.y).abs()) } else { ((s.y - pos.y).abs(), (s.x - pos.x).abs()) };
                if off < 5.0 && along > 12.0 && best.is_none_or(|(b, _)| off < b) {
                    best = Some((off, other));
                }
            }
            if let Some((_, other)) = best {
                at[axis] = other[axis];
                aligned[axis] = Some(other);
            }
        }
        Some(Snap { here: Anchor { id: None, at, on: Attach::None }, inferred, aligned })
    }

    /// Join `point` to whatever it was dropped on: merge it into another point,
    /// or tie it to the middle of a line or to a curve.
    fn attach_point(&mut self, point: Id, target: Anchor) {
        let before = self.geo.clone();
        match (target.id, target.on) {
            (Some(other), _) => {
                // One point takes the place of the other everywhere.
                let swap = |id: &mut Id| {
                    if *id == point {
                        *id = other;
                    }
                };
                for curve in &mut self.geo.curves {
                    match &mut curve.kind {
                        CurveKind::Line { a, b } => [a, b].into_iter().for_each(swap),
                        CurveKind::Circle { center, .. } => swap(center),
                        CurveKind::Arc { center, start, end } => [center, start, end].into_iter().for_each(swap),
                        CurveKind::Spline { points } => points.iter_mut().for_each(swap),
                        CurveKind::Ellipse { center, major, minor } => [center, major, minor].into_iter().for_each(swap),
                    }
                }
                self.geo.curves.retain(|c| !matches!(c.kind, CurveKind::Line { a, b } if a == b));
                let json = serde_json::to_value(&self.geo.constraints).unwrap_or_default();
                // Constraints name points by id in several fields; rewrite them all at once.
                fn rewrite(v: &mut serde_json::Value, from: Id, to: Id) {
                    if let serde_json::Value::Object(map) = v {
                        for key in ["a", "b", "point"] {
                            if map.get(key).and_then(|x| x.as_u64()) == Some(from as u64) && !(key != "point" && map.get("type").and_then(|t| t.as_str()).is_some_and(|t| matches!(t, "parallel" | "perpendicular" | "equal_length" | "equal_radius" | "angle"))) {
                                map.insert(key.into(), serde_json::json!(to));
                            }
                        }
                    }
                }
                let mut json = json;
                if let serde_json::Value::Array(items) = &mut json {
                    items.iter_mut().for_each(|c| rewrite(c, point, other));
                }
                if let Ok(constraints) = serde_json::from_value::<Vec<Constraint>>(json) {
                    self.geo.constraints = constraints;
                }
                // A relation between a point and itself says nothing.
                self.geo.constraints.retain(|c| {
                    let (p, _) = refs(&c.kind);
                    !(p.len() == 2 && p[0] == p[1])
                });
                self.geo.points.retain(|p| p.id != point);
                tidy(&mut self.geo);
            }
            (None, Attach::Midpoint(line)) => drop(new_constraint(&mut self.geo, K::Midpoint { point, line })),
            (None, Attach::Line(line)) => drop(new_constraint(&mut self.geo, K::PointOnLine { point, line })),
            (None, Attach::Circle(circle)) => drop(new_constraint(&mut self.geo, K::PointOnCircle { point, circle })),
            (None, Attach::Quadrant(circle, k)) => tie_to_quadrant(&mut self.geo, point, circle, k),
            (None, Attach::Part(_)) => {
                if let Some(p) = self.geo.points.iter_mut().find(|p| p.id == point) {
                    p.at = target.at;
                }
                new_constraint(&mut self.geo, K::Fixed { point });
            }
            (None, Attach::None | Attach::PartEdge) => return,
        }
        let redundant = self.report.redundant;
        if self.commit(before, "") && self.report.redundant > redundant {
            self.undo();
            self.redo.clear();
        }
    }

    fn place(&mut self, pos: Pos2, camera: &Camera, rect: Rect) {
        let Some(Snap { here, inferred, .. }) = self.snap(pos, camera, rect) else { return };
        // A click on top of the previous one ends a chain and is otherwise ignored.
        if let Some(last) = self.clicks.last() {
            if self.to_screen(last.at, camera, rect).is_some_and(|a| a.distance(pos) < 3.0) {
                if self.tool.chains() {
                    self.clicks.clear();
                    self.chain_start = None;
                }
                return;
            }
        }
        self.click_at(here, inferred);
    }

    /// One click of the current drawing tool, in sketch coordinates.
    pub fn click_at(&mut self, here: Anchor, inferred: Option<Relation>) {
        if !self.tool.draws() {
            return;
        }
        if self.tool == Tool::Spline {
            // Clicking the first point again closes the curve.
            let back_at_start = self.clicks.first().is_some_and(|f| (here.id.is_some() && here.id == f.id) || length(sub(here.at, f.at)) < 1e-9);
            if back_at_start && self.clicks.len() >= 3 {
                self.finish_spline(true);
            } else if !back_at_start {
                self.clicks.push(here);
            }
            return;
        }
        if self.clicks.len() < self.tool.clicks_before_last() {
            if self.tool == Tool::TangentArc {
                let ends_line = here.id.is_some_and(|id| self.geo.curves.iter().any(|c| matches!(c.kind, CurveKind::Line { a, b } if a == id || b == id)));
                if !ends_line {
                    self.message = Some("Start a tangent arc from the end of a line.".into());
                    return;
                }
            }
            self.clicks.push(here);
            return;
        }
        let before = self.geo.clone();
        match build_shape(&mut self.geo, self.tool, &self.clicks, here, inferred, self.polygon_sides) {
            Err(problem) => {
                self.geo = before;
                if !problem.is_empty() {
                    self.message = Some(problem.into());
                } else if self.tool.chains() {
                    self.clicks.clear();
                    self.chain_start = None;
                }
            }
            Ok(end) => {
                let start = self.clicks[0];
                let committed = self.commit(before, "That shape conflicts with the relations already in the sketch.");
                self.clicks.clear();
                match (committed && self.tool.chains(), end) {
                    (true, Some(end)) if self.chain_start != Some(end) => {
                        // Keep drawing from where the last line ended, until the outline closes.
                        self.chain_start = self.chain_start.or(start.id).or_else(|| self.geo.curves.last().and_then(|c| curve_points(&c.kind).first().copied()));
                        if let Some(at) = self.geo.point(end) {
                            self.clicks.push(Anchor { id: Some(end), at, on: Attach::None });
                        }
                    }
                    _ => self.chain_start = None,
                }
            }
        }
    }

    /// Turn the clicks so far into a spline. Open ones need two points, closed ones three.
    pub fn finish_spline(&mut self, closed: bool) {
        let clicks = std::mem::take(&mut self.clicks);
        if clicks.len() < if closed { 3 } else { 2 } {
            return;
        }
        let before = self.geo.clone();
        let mut points: Vec<Id> = clicks.into_iter().map(|c| pid(&mut self.geo, c)).collect();
        if closed {
            points.push(points[0]);
        }
        new_curve(&mut self.geo, CurveKind::Spline { points }, false);
        self.commit(before, "That spline conflicts with the relations already in the sketch.");
    }

    // --- dimensions ----------------------------------------------------------

    /// The middle of what a dimension measures. Its label is stored relative to this.
    fn dim_anchor(&self, kind: &K) -> Option<V2> {
        let g = &self.geo;
        Some(match kind {
            K::Distance { a, b, .. } | K::HorizontalDistance { a, b, .. } | K::VerticalDistance { a, b, .. } => mul(add(g.point(*a)?, g.point(*b)?), 0.5),
            K::PointLineDistance { point, line, .. } => {
                let p = g.point(*point)?;
                let (a, b) = self.line_ends(*line)?;
                let d = unit(sub(b, a));
                let foot = add(a, mul(d, dot(sub(p, a), d)));
                mul(add(p, foot), 0.5)
            }
            K::Radius { circle, .. } | K::Diameter { circle, .. } => match g.curve(*circle)?.kind {
                CurveKind::Circle { center, .. } | CurveKind::Arc { center, .. } => g.point(center)?,
                _ => return None,
            },
            K::Angle { a, b, .. } => {
                let ((a1, a2), (b1, b2)) = (self.line_ends(*a)?, self.line_ends(*b)?);
                let (d1, d2) = (sub(a2, a1), sub(b2, b1));
                let denom = cross(d1, d2);
                if denom.abs() < 1e-9 {
                    a1
                } else {
                    add(a1, mul(d1, cross(sub(b1, a1), d2) / denom))
                }
            }
            _ => return None,
        })
    }

    /// The constraint the dimension tool would add for what is picked, given where the pointer is.
    /// Between two points the pointer chooses: above or below gives a horizontal
    /// dimension, beside gives a vertical one, anywhere else measures straight across.
    fn dim_kind(&self, target: DimTarget, cursor: V2) -> Option<K> {
        let g = &self.geo;
        let between = |a: Id, b: Id| -> Option<K> {
            let (pa, pb) = (g.point(a)?, g.point(b)?);
            let (dx, dy) = ((pb[0] - pa[0]).abs(), (pb[1] - pa[1]).abs());
            let inside = |k: usize| cursor[k] > pa[k].min(pb[k]) && cursor[k] < pa[k].max(pb[k]);
            let straight = K::Distance { a, b, value: length(sub(pb, pa)) };
            Some(if dx < 1e-9 || dy < 1e-9 {
                straight
            } else if inside(0) && !inside(1) {
                K::HorizontalDistance { a, b, value: dx }
            } else if inside(1) && !inside(0) {
                K::VerticalDistance { a, b, value: dy }
            } else {
                straight
            })
        };
        match target {
            DimTarget::Point(_) => None,
            DimTarget::Line(line) => match g.curve(line)?.kind {
                CurveKind::Line { a, b } => between(a, b),
                _ => None,
            },
            DimTarget::Points(a, b) => between(a, b),
            DimTarget::PointLine(point, line) => {
                let (a, b) = self.line_ends(line)?;
                let value = (cross(sub(g.point(point)?, a), unit(sub(b, a)))).abs();
                (value > 1e-9).then_some(K::PointLineDistance { point, line, value })
            }
            DimTarget::Lines(a, b) => {
                let ((a1, a2), (b1, b2)) = (self.line_ends(a)?, self.line_ends(b)?);
                let (d1, d2) = (sub(a2, a1), sub(b2, b1));
                let value = cross(d1, d2).atan2(dot(d1, d2)).abs().to_degrees();
                (value > 1e-6).then_some(K::Angle { a, b, value })
            }
            DimTarget::Round(circle) => match g.curve(circle)?.kind {
                CurveKind::Circle { radius, .. } => Some(K::Diameter { circle, value: radius * 2.0 }),
                CurveKind::Arc { .. } => Some(K::Radius { circle, value: g.radius(circle)? }),
                _ => None,
            },
        }
    }

    fn add_dimension(&mut self, kind: K, label_at: Option<V2>) {
        let before = self.geo.clone();
        let redundant = self.report.redundant;
        let label = label_at.zip(self.dim_anchor(&kind)).map(|(at, anchor)| sub(at, anchor));
        let id = new_constraint(&mut self.geo, kind);
        if let Some(c) = self.geo.constraints.last_mut() {
            c.label = label;
        }
        self.dim_target = None;
        if self.commit(before, "That dimension conflicts with the ones already there.") {
            if self.report.redundant > redundant {
                // Already determined by other constraints: a second driving value would only fight them.
                self.undo();
                self.redo.clear();
                self.message = Some("That size is already set by other dimensions and relations.".into());
                return;
            }
            let text = self.geo.constraints.iter().find(|c| c.id == id).and_then(|c| c.kind.value()).map(format_value).unwrap_or_default();
            self.dim_edit = Some(DimEdit { constraint: id, text, is_new: true, needs_focus: true });
        }
    }

    /// One click of the dimension tool. Picking builds up what to measure; a
    /// click that adds nothing new places the dimension where the pointer is.
    pub fn dimension_click(&mut self, pick: Option<Pick>, cursor: V2) {
        let is_line = |id: Id| matches!(self.geo.curve(id).map(|c| &c.kind), Some(CurveKind::Line { .. }));
        let next = match (self.dim_target, pick) {
            (None, Some(Pick::Constraint(id))) => {
                self.edit_dimension(id);
                return;
            }
            (None, Some(Pick::Curve(id))) => Some(if is_line(id) { DimTarget::Line(id) } else { DimTarget::Round(id) }),
            (None, Some(Pick::Point(id))) => Some(DimTarget::Point(id)),
            (None, None) => None,
            (Some(DimTarget::Point(p)), Some(Pick::Point(q))) if p != q => Some(DimTarget::Points(p, q)),
            (Some(DimTarget::Point(p)), Some(Pick::Curve(l))) if is_line(l) => Some(DimTarget::PointLine(p, l)),
            (Some(DimTarget::Point(_)), _) => None,
            (Some(DimTarget::Line(l)), Some(Pick::Curve(m))) if m != l && is_line(m) => {
                let parallel = self.line_ends(l).zip(self.line_ends(m)).is_some_and(|((a1, a2), (b1, b2))| cross(unit(sub(a2, a1)), unit(sub(b2, b1))).abs() < 1e-6);
                match (parallel, self.geo.curve(m).map(|c| c.kind.clone())) {
                    (true, Some(CurveKind::Line { a, .. })) => Some(DimTarget::PointLine(a, l)),
                    _ => Some(DimTarget::Lines(l, m)),
                }
            }
            (Some(DimTarget::Line(l)), Some(Pick::Point(p))) if self.geo.curve(l).is_some_and(|c| !curve_points(&c.kind).contains(&p)) => Some(DimTarget::PointLine(p, l)),
            (Some(target), _) => {
                match self.dim_kind(target, cursor) {
                    Some(kind) => self.add_dimension(kind, Some(cursor)),
                    None => self.dim_target = None,
                }
                return;
            }
        };
        self.dim_target = next;
    }

    fn edit_dimension(&mut self, id: Id) {
        if let Some(value) = self.geo.constraints.iter().find(|c| c.id == id).and_then(|c| c.kind.value()) {
            self.dim_edit = Some(DimEdit { constraint: id, text: format_value(value), is_new: false, needs_focus: true });
        }
    }

    pub fn apply_dim_edit(&mut self) {
        let Some(edit) = self.dim_edit.take() else { return };
        let Some(value) = parse_value(&edit.text).filter(|v| *v > 0.0) else {
            self.message = Some("Enter a number greater than zero.".into());
            self.dim_edit = Some(DimEdit { needs_focus: true, ..edit });
            return;
        };
        let before = self.geo.clone();
        if let Some(c) = self.geo.constraints.iter_mut().find(|c| c.id == edit.constraint) {
            c.kind.set_value(value);
        }
        // The undo step for a new dimension was already recorded when it was created.
        if edit.is_new {
            self.resolve();
            if self.report.status == Status::OverDefined {
                self.geo = before;
                self.geo.constraints.retain(|c| c.id != edit.constraint);
                self.undo.pop();
                self.resolve();
                self.message = Some("That value cannot be reached with the other constraints, so the dimension was not added.".into());
            }
        } else {
            self.commit(before, "That value cannot be reached with the other constraints, so it was not changed.");
        }
    }

    fn cancel_dim_edit(&mut self) {
        if let Some(edit) = self.dim_edit.take() {
            if edit.is_new {
                self.geo.constraints.retain(|c| c.id != edit.constraint);
                self.undo.pop();
                self.resolve();
            }
        }
    }

    /// A value changed in the side panel: apply it live, and remember where we started for undo.
    fn panel_set_value(&mut self, id: Id, value: f64) {
        if self.panel_edit.as_ref().map(|e| e.0) != Some(id) {
            self.flush_panel_edit();
            self.panel_edit = Some((id, self.geo.clone()));
        }
        let mut trial = self.geo.clone();
        if let Some(c) = trial.constraints.iter_mut().find(|c| c.id == id) {
            c.kind.set_value(value);
        }
        let report = sketch::solve(&mut trial, None);
        if report.status == Status::OverDefined {
            self.message = Some("That value cannot be reached with the other constraints, so it was not changed.".into());
        } else {
            self.geo = trial;
            self.report = report;
        }
    }
    fn flush_panel_edit(&mut self) {
        if let Some((_, before)) = self.panel_edit.take() {
            if before != self.geo {
                self.undo.push(before);
                self.redo.clear();
            }
        }
    }

    // --- input ---------------------------------------------------------------

    /// Handle input and draw the sketch over the viewport.
    pub fn ui(&mut self, ui: &mut egui::Ui, rect: Rect, response: &Response, camera: &Camera) {
        let pointer = response.hover_pos();
        let hovered = pointer.and_then(|p| self.hit_test(p, camera, rect));
        let cursor = pointer.and_then(|p| self.from_screen(p, camera, rect));
        let shift = ui.input(|i| i.modifiers.shift);

        if self.dim_edit.is_none() && self.pattern.is_none() {
            match self.tool {
                Tool::Trim => {
                    if let (true, Some(Pick::Curve(id)), Some(at)) = (response.clicked(), hovered, cursor) {
                        self.trim_at(id, at);
                    }
                }
                Tool::Fillet | Tool::Chamfer => {
                    if response.clicked() {
                        match hovered {
                            Some(Pick::Point(p)) if self.tool == Tool::Chamfer => self.chamfer_corner(p),
                            Some(Pick::Point(p)) => self.fillet_corner(p),
                            _ => self.message = Some("Click the corner point where two lines meet.".into()),
                        }
                    }
                }
                Tool::Select => {
                    if response.drag_started_by(egui::PointerButton::Primary) {
                        let origin = ui.input(|i| i.pointer.press_origin());
                        match origin.and_then(|p| self.hit_test(p, camera, rect)) {
                            Some(Pick::Point(id)) if id != ORIGIN => self.drag = Some(Drag::Point { id, before: self.geo.clone(), moved: false }),
                            Some(Pick::Constraint(id)) if self.geo.constraints.iter().any(|c| c.id == id && c.kind.value().is_some()) => self.drag = Some(Drag::Label { id, before: self.geo.clone(), moved: false }),
                            // Starting on empty space draws a selection box.
                            None => self.band = origin,
                            _ => {}
                        }
                    }
                    if let (true, Some(target)) = (response.dragged_by(egui::PointerButton::Primary), cursor) {
                        match &mut self.drag {
                            Some(Drag::Point { id, moved, .. }) => {
                                let mut trial = self.geo.clone();
                                let report = sketch::solve(&mut trial, Some((*id, target)));
                                if report.status != Status::OverDefined {
                                    *moved = true;
                                    self.geo = trial;
                                    self.report = report;
                                }
                            }
                            Some(Drag::Label { id, moved, .. }) => {
                                let id = *id;
                                *moved = true;
                                let anchor = self.geo.constraints.iter().find(|c| c.id == id).and_then(|c| self.dim_anchor(&c.kind));
                                if let (Some(anchor), Some(c)) = (anchor, self.geo.constraints.iter_mut().find(|c| c.id == id)) {
                                    c.label = Some(sub(target, anchor));
                                }
                            }
                            None => {}
                        }
                    }
                    if response.drag_stopped() {
                        if let (Some(start), Some(end)) = (self.band.take(), ui.input(|i| i.pointer.interact_pos())) {
                            self.select_in_box(start, end, shift, camera, rect);
                        }
                        match self.drag.take() {
                            Some(Drag::Point { id, before, moved: true }) => {
                                self.resolve();
                                self.undo.push(before);
                                self.redo.clear();
                                // Dropped on a point, a midpoint or a curve: join them.
                                let own: Vec<Id> = self.geo.curves.iter().filter(|c| curve_points(&c.kind).contains(&id)).map(|c| c.id).collect();
                                let target = ui.input(|i| i.pointer.interact_pos()).and_then(|p| self.attach_at(p, camera, rect, &[id], &own));
                                if let Some(target) = target {
                                    self.attach_point(id, target);
                                }
                            }
                            Some(Drag::Label { before, moved: true, .. }) => {
                                self.undo.push(before);
                                self.redo.clear();
                            }
                            _ => {}
                        }
                    }
                    if response.double_clicked() {
                        if let Some(Pick::Constraint(id)) = hovered {
                            self.edit_dimension(id);
                        }
                    } else if response.clicked() {
                        match hovered {
                            Some(pick) if shift => {
                                if let Some(i) = self.selection.iter().position(|p| *p == pick) {
                                    self.selection.remove(i);
                                } else {
                                    self.selection.push(pick);
                                }
                            }
                            Some(pick) => self.selection = vec![pick],
                            None => self.selection.clear(),
                        }
                    }
                }
                Tool::Dimension => {
                    if response.clicked() {
                        if let Some(cursor) = cursor {
                            self.dimension_click(hovered, cursor);
                        }
                    }
                    if response.secondary_clicked() {
                        self.dim_target = None;
                    }
                }
                _ => {
                    if self.tool == Tool::Spline && (response.double_clicked() || response.secondary_clicked()) {
                        self.finish_spline(false);
                    } else if response.double_clicked() && self.tool.chains() {
                        self.clicks.clear();
                        self.chain_start = None;
                    } else if response.clicked() {
                        if let Some(pos) = pointer {
                            self.place(pos, camera, rect);
                        }
                    }
                    if response.secondary_clicked() {
                        self.clicks.clear();
                        self.chain_start = None;
                    }
                }
            }
        }

        self.labels = self.draw(ui, rect, camera, pointer, hovered);
        if let (Some(start), Some(end)) = (self.band, ui.input(|i| i.pointer.interact_pos())) {
            // Left to right takes what is wholly inside (solid outline); right to left takes anything it touches (dashed).
            let band = Rect::from_two_pos(start, end);
            let painter = ui.painter_at(rect);
            painter.rect_filled(band, 0.0, theme::accent().gamma_multiply(0.10));
            if end.x >= start.x {
                painter.rect_stroke(band, 0.0, Stroke::new(1.0, theme::accent()), egui::StrokeKind::Inside);
            } else {
                let corners = [band.left_top(), band.right_top(), band.right_bottom(), band.left_bottom(), band.left_top()];
                painter.extend(egui::Shape::dashed_line(&corners, Stroke::new(1.0, theme::accent()), 5.0, 4.0));
            }
        }
    }

    // --- drawing -------------------------------------------------------------

    fn draw_grid(&self, painter: &egui::Painter, rect: Rect, camera: &Camera, upp: f64) {
        let screen = |p: V2| self.to_screen(p, camera, rect);
        // A spacing that lands near 48 points on screen, from the 1-2-5 series.
        let raw = upp * 48.0;
        let decade = 10f64.powf(raw.log10().floor());
        let step = [1.0, 2.0, 5.0, 10.0].into_iter().map(|m| m * decade).find(|s| *s >= raw).unwrap_or(decade * 10.0);
        let corners: Vec<V2> = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()].into_iter().filter_map(|c| self.from_screen(c, camera, rect)).collect();
        if corners.len() != 4 {
            return;
        }
        let lo = [corners.iter().map(|c| c[0]).fold(f64::INFINITY, f64::min), corners.iter().map(|c| c[1]).fold(f64::INFINITY, f64::min)];
        let hi = [corners.iter().map(|c| c[0]).fold(f64::NEG_INFINITY, f64::max), corners.iter().map(|c| c[1]).fold(f64::NEG_INFINITY, f64::max)];
        if (hi[0] - lo[0]) / step > 240.0 || (hi[1] - lo[1]) / step > 240.0 {
            return;
        }
        let grid = Stroke::new(1.0, theme::grid(false));
        let major = Stroke::new(1.0, theme::grid(true));
        for axis in 0..2 {
            let other = 1 - axis;
            let mut k = (lo[axis] / step).floor() as i64;
            while (k as f64) * step <= hi[axis] {
                let v = k as f64 * step;
                let (mut a, mut b) = ([0.0; 2], [0.0; 2]);
                (a[axis], a[other], b[axis], b[other]) = (v, lo[other], v, hi[other]);
                if let (Some(a), Some(b)) = (screen(a), screen(b)) {
                    let axis_color = if axis == 0 { theme::AXIS_Y } else { theme::AXIS_X };
                    painter.line_segment([a, b], if k == 0 { Stroke::new(1.0, axis_color.gamma_multiply(0.55)) } else if k % 5 == 0 { major } else { grid });
                }
                k += 1;
            }
        }
    }

    /// Draws one dimension and returns the rectangle of its value, for clicking.
    fn draw_dimension(&self, painter: &egui::Painter, rect: Rect, camera: &Camera, dim: &DimensionLayout, color: Color32, text_color: Color32, show_text: bool) -> Option<Rect> {
        let screen = |p: V2| self.to_screen(p, camera, rect);
        let stroke = Stroke::new(1.0, color);
        for [a, b] in &dim.extension {
            let (Some(a), Some(b)) = (screen(*a), screen(*b)) else { continue };
            let d = b - a;
            if d.length() > 1.0 {
                let d = d.normalized();
                painter.line_segment([a + d * 4.0, b + d * 6.0], stroke);
            }
        }
        let line: Vec<Pos2> = dim.line.iter().filter_map(|p| screen(*p)).collect();
        painter.line(line, stroke);
        for (tip, direction) in &dim.arrows {
            let (Some(tip_s), Some(ahead)) = (screen(*tip), screen(add(*tip, *direction))) else { continue };
            if (ahead - tip_s).length() < 1e-3 {
                continue;
            }
            let d = (ahead - tip_s).normalized();
            let n = egui::vec2(-d.y, d.x);
            painter.add(egui::Shape::convex_polygon(vec![tip_s, tip_s - d * 9.0 + n * 3.0, tip_s - d * 9.0 - n * 3.0], color, Stroke::NONE));
        }
        let at = screen(dim.label)?;
        if !show_text {
            return Some(Rect::from_center_size(at, egui::vec2(84.0, 26.0)));
        }
        let galley = painter.layout_no_wrap(dim.text.clone(), FontId::proportional(13.0), text_color);
        let plate = Rect::from_center_size(at, galley.size() + egui::vec2(10.0, 4.0));
        // The plate hides the dimension line behind the value, as on a drawing.
        painter.rect_filled(plate, 3.0, theme::viewport());
        painter.galley(plate.center() - galley.size() / 2.0, galley, text_color);
        Some(plate)
    }

    /// Draws the sketch and returns where each dimension and relation label ended up, for clicking.
    fn draw(&self, ui: &mut egui::Ui, rect: Rect, camera: &Camera, pointer: Option<Pos2>, hovered: Option<Pick>) -> Vec<(Id, Rect)> {
        let painter = ui.painter_at(rect);
        let upp = camera.units_per_point(rect) as f64;
        let screen = |p: V2| self.to_screen(p, camera, rect);
        self.draw_grid(&painter, rect, camera, upp);

        // Whatever a selected or pointed-at relation refers to lights up with it.
        let (mut lit_points, mut lit_curves) = (vec![], vec![]);
        for c in &self.geo.constraints {
            if self.highlight == Some(c.id) || hovered == Some(Pick::Constraint(c.id)) || self.selection.contains(&Pick::Constraint(c.id)) {
                let (p, cv) = refs(&c.kind);
                lit_points.extend(p);
                lit_curves.extend(cv);
            }
        }
        let picked: Vec<Pick> = match self.dim_target {
            Some(DimTarget::Point(p)) => vec![Pick::Point(p)],
            Some(DimTarget::Points(a, b)) => vec![Pick::Point(a), Pick::Point(b)],
            Some(DimTarget::Line(l) | DimTarget::Round(l)) => vec![Pick::Curve(l)],
            Some(DimTarget::PointLine(p, l)) => vec![Pick::Point(p), Pick::Curve(l)],
            Some(DimTarget::Lines(a, b)) => vec![Pick::Curve(a), Pick::Curve(b)],
            None => vec![],
        };

        // Curves: blue can still move, white is pinned down, amber is selected.
        for curve in &self.geo.curves {
            let pick = Pick::Curve(curve.id);
            let selected = self.selection.contains(&pick) || picked.contains(&pick);
            let lit = lit_curves.contains(&curve.id);
            let color = if selected {
                theme::select()
            } else if lit {
                theme::good()
            } else if curve.construction {
                theme::muted()
            } else if self.curve_is_free(curve) {
                theme::accent()
            } else {
                theme::defined()
            };
            let width = if selected || lit || hovered == Some(pick) { 2.6 } else { 1.8 };
            let points: Vec<Pos2> = self.outline(&curve.kind).iter().filter_map(|p| screen(*p)).collect();
            if curve.construction {
                painter.extend(egui::Shape::dashed_line(&points, Stroke::new(if selected || lit { 1.8 } else { 1.2 }, color), 7.0, 4.0));
            } else {
                painter.line(points, Stroke::new(width, color));
            }
        }

        // Points: black is pinned down, blue can still move.
        for point in &self.geo.points {
            let Some(s) = screen(point.at) else { continue };
            let pick = Pick::Point(point.id);
            let selected = self.selection.contains(&pick) || picked.contains(&pick);
            let lit = lit_points.contains(&point.id);
            let free = self.report.free_points.contains(&point.id);
            let radius = if selected || lit || hovered == Some(pick) { 5.0 } else { 3.6 };
            let (fill, ring) = if selected {
                (theme::select(), theme::viewport())
            } else if lit {
                (theme::good(), theme::viewport())
            } else if free {
                (theme::accent(), theme::viewport())
            } else {
                // Pinned down: black, as on a drawing. On the dark theme a light ring keeps it visible.
                (Color32::from_rgb(8, 9, 11), if theme::is_dark() { theme::text() } else { theme::viewport() })
            };
            painter.circle_filled(s, radius, fill);
            painter.circle_stroke(s, radius, Stroke::new(1.2, ring));
        }
        if let Some(o) = screen([0.0, 0.0]) {
            let pick = Pick::Point(ORIGIN);
            let highlighted = hovered == Some(pick) || self.selection.contains(&pick) || picked.contains(&pick) || lit_points.contains(&ORIGIN);
            let color = if highlighted { theme::select() } else { theme::muted() };
            painter.circle_stroke(o, 5.0, Stroke::new(1.5, color));
            painter.line_segment([o - egui::vec2(8.0, 0.0), o + egui::vec2(8.0, 0.0)], Stroke::new(1.0, color));
            painter.line_segment([o - egui::vec2(0.0, 8.0), o + egui::vec2(0.0, 8.0)], Stroke::new(1.0, color));
        }

        // Relations (small badges) and dimensions.
        let mut stacked: std::collections::HashMap<(i32, i32), f32> = std::collections::HashMap::new();
        let mut labels = Vec::new();
        let editing = self.dim_edit.as_ref().map(|e| e.constraint);
        for constraint in &self.geo.constraints {
            let pick = Pick::Constraint(constraint.id);
            let selected = self.selection.contains(&pick);
            let lit = self.highlight == Some(constraint.id) || hovered == Some(pick);
            if let Some(dim) = self.dimension_layout(&constraint.kind, constraint.label, upp * 26.0) {
                let (line, text) = if selected {
                    (theme::select(), theme::select())
                } else if lit {
                    (theme::accent(), theme::accent())
                } else {
                    (theme::muted(), theme::text())
                };
                if let Some(plate) = self.draw_dimension(&painter, rect, camera, &dim, line, text, editing != Some(constraint.id)) {
                    labels.push((constraint.id, plate.expand(3.0)));
                }
            } else if let Some((anchor, glyph)) = self.relation_badge(&constraint.kind) {
                let Some(base) = screen(anchor) else { continue };
                let key = (base.x.round() as i32 / 4, base.y.round() as i32 / 4);
                let slot = stacked.entry(key).or_insert(0.0);
                let center = base + egui::vec2(13.0 + *slot * 17.0, -13.0);
                *slot += 1.0;
                let badge = Rect::from_center_size(center, egui::vec2(15.0f32.max(glyph.chars().count() as f32 * 6.0 + 6.0), 15.0));
                let (fill, ink) = if selected {
                    (theme::select(), theme::viewport())
                } else if lit {
                    (theme::good(), theme::viewport())
                } else {
                    (theme::good().gamma_multiply(0.22), theme::good())
                };
                painter.rect_filled(badge, 4.0, fill);
                painter.text(badge.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(10.5), ink);
                labels.push((constraint.id, badge));
            }
        }

        // The dimension about to be placed follows the pointer.
        if let (Tool::Dimension, Some(target), Some(cursor), true) = (self.tool, self.dim_target, pointer.and_then(|p| self.from_screen(p, camera, rect)), self.dim_edit.is_none()) {
            if let Some(kind) = self.dim_kind(target, cursor) {
                let label = self.dim_anchor(&kind).map(|anchor| sub(cursor, anchor));
                if let Some(dim) = self.dimension_layout(&kind, label, upp * 26.0) {
                    self.draw_dimension(&painter, rect, camera, &dim, theme::accent(), theme::accent(), true);
                }
            }
        }

        // A point being dragged shows what it would join if dropped here.
        if let (Some(Drag::Point { id, .. }), Some(pos)) = (&self.drag, pointer) {
            let own: Vec<Id> = self.geo.curves.iter().filter(|c| curve_points(&c.kind).contains(id)).map(|c| c.id).collect();
            if let Some(target) = self.attach_at(pos, camera, rect, &[*id], &own) {
                if let Some(s) = screen(target.at) {
                    painter.circle_stroke(s, 8.0, Stroke::new(1.6, theme::select()));
                    let what = match (target.id, target.on) {
                        (Some(_), _) => "Merge points",
                        (None, Attach::Midpoint(_)) => "Midpoint",
                        (None, Attach::Quadrant(..)) => "Quadrant",
                        (None, Attach::Part(what)) => what,
                        (None, Attach::PartEdge) => "On edge",
                        _ => "On curve",
                    };
                    painter.text(s + egui::vec2(14.0, -14.0), Align2::LEFT_BOTTOM, what, FontId::proportional(11.5), theme::select());
                }
            }
        }

        // Copies a pattern would add.
        if let Some(pattern) = &self.pattern {
            let mut trial = self.geo.clone();
            let first_new = trial.next_curve_id();
            build_pattern(&mut trial, pattern);
            for curve in trial.curves.iter().filter(|c| c.id >= first_new) {
                let points: Vec<Pos2> = curve_outline(&trial, &curve.kind).iter().filter_map(|p| screen(*p)).collect();
                painter.line(points, Stroke::new(1.6, theme::accent()));
            }
            if let (PatternKind::Circular, Some(c)) = (pattern.kind, screen(pattern.center.at)) {
                painter.circle_stroke(c, 6.0, Stroke::new(1.5, theme::select()));
            }
        }

        // The part's corners, edge middles and hole centres near the pointer, so they can be aimed at.
        if let (Some(pos), true) = (pointer, self.tool.draws() || self.drag.is_some()) {
            for (at, _) in &self.part_marks {
                if let Some(s) = screen(*at).filter(|s| s.distance(pos) < 70.0) {
                    painter.rect_stroke(Rect::from_center_size(s, egui::vec2(6.0, 6.0)), 0.0, Stroke::new(1.0, theme::muted()), egui::StrokeKind::Middle);
                }
            }
        }

        // Circles and arcs offer their four quadrant points: show them on the ones near the pointer.
        if let (Some(pos), true) = (pointer, self.tool.draws() || self.drag.is_some()) {
            for curve in &self.geo.curves {
                for (_, at) in self.quadrants(curve.id) {
                    if let Some(s) = screen(at).filter(|s| s.distance(pos) < 70.0) {
                        let h = 3.5;
                        painter.add(egui::Shape::closed_line(vec![s + egui::vec2(0.0, -h), s + egui::vec2(h, 0.0), s + egui::vec2(0.0, h), s + egui::vec2(-h, 0.0)], Stroke::new(1.2, theme::muted())));
                    }
                }
            }
        }

        // Every line offers its middle: show it on the lines near the pointer.
        if let (Some(pos), true) = (pointer, self.tool.draws() || self.drag.is_some()) {
            for curve in &self.geo.curves {
                let Some((a, b)) = self.line_ends(curve.id) else { continue };
                let (Some(sa), Some(sb), Some(mid)) = (screen(a), screen(b), screen(mul(add(a, b), 0.5))) else { continue };
                if distance_to_segment(pos, sa, sb) < 40.0 && sa.distance(sb) > 30.0 {
                    let h = 4.0;
                    painter.add(egui::Shape::closed_line(vec![mid + egui::vec2(0.0, -h), mid + egui::vec2(h, h * 0.75), mid + egui::vec2(-h, h * 0.75)], Stroke::new(1.2, theme::muted())));
                }
            }
        }

        // What the current drawing tool is about to add.
        if let (Some(pos), true) = (pointer, self.dim_edit.is_none() && self.tool.draws()) {
            if let Some(Snap { here, inferred, aligned }) = self.snap(pos, camera, rect) {
                let preview = Stroke::new(1.5, theme::accent().gamma_multiply(0.8));
                let Some(cursor) = screen(here.at) else { return labels };
                // Say what the click would catch, at the place it would catch it.
                let mark = Stroke::new(1.6, theme::select());
                let caught = match (here.id, here.on) {
                    (Some(_), _) => {
                        painter.circle_stroke(cursor, 7.0, mark);
                        "Point"
                    }
                    (None, Attach::Midpoint(_)) => {
                        let h = 7.0;
                        painter.add(egui::Shape::closed_line(vec![cursor + egui::vec2(0.0, -h), cursor + egui::vec2(h, h * 0.75), cursor + egui::vec2(-h, h * 0.75)], mark));
                        "Midpoint"
                    }
                    (None, Attach::Line(_) | Attach::Circle(_)) => {
                        painter.line_segment([cursor - egui::vec2(5.0, 5.0), cursor + egui::vec2(5.0, 5.0)], mark);
                        painter.line_segment([cursor - egui::vec2(5.0, -5.0), cursor + egui::vec2(5.0, -5.0)], mark);
                        if matches!(here.on, Attach::Line(_)) { "On line" } else { "On curve" }
                    }
                    (None, Attach::Quadrant(..)) => {
                        let h = 6.5;
                        painter.add(egui::Shape::closed_line(vec![cursor + egui::vec2(0.0, -h), cursor + egui::vec2(h, 0.0), cursor + egui::vec2(0.0, h), cursor + egui::vec2(-h, 0.0)], mark));
                        "Quadrant"
                    }
                    (None, Attach::Part(what)) => {
                        painter.rect_stroke(Rect::from_center_size(cursor, egui::vec2(11.0, 11.0)), 1.0, mark, egui::StrokeKind::Middle);
                        what
                    }
                    (None, Attach::PartEdge) => {
                        painter.line_segment([cursor - egui::vec2(5.0, 5.0), cursor + egui::vec2(5.0, 5.0)], mark);
                        painter.line_segment([cursor - egui::vec2(5.0, -5.0), cursor + egui::vec2(5.0, -5.0)], mark);
                        "On edge"
                    }
                    (None, Attach::None) => "",
                };
                if !caught.is_empty() {
                    painter.text(cursor + egui::vec2(14.0, -14.0), Align2::LEFT_BOTTOM, caught, FontId::proportional(11.5), theme::select());
                }
                for other in aligned.into_iter().flatten() {
                    if let Some(s) = screen(other) {
                        painter.extend(egui::Shape::dashed_line(&[s, cursor], Stroke::new(1.0, theme::good()), 4.0, 4.0));
                    }
                }
                let mut note = String::new();
                if self.tool == Tool::Spline && !self.clicks.is_empty() {
                    let through: Vec<V2> = self.clicks.iter().map(|c| c.at).chain([here.at]).collect();
                    let points: Vec<Pos2> = spline_outline(&through, false).iter().filter_map(|p| screen(*p)).collect();
                    painter.line(points, preview);
                } else if self.clicks.len() >= self.tool.clicks_before_last() && !self.clicks.is_empty() {
                    let mut trial = self.geo.clone();
                    let first_new = trial.next_curve_id();
                    if build_shape(&mut trial, self.tool, &self.clicks, here, inferred, self.polygon_sides).is_ok() {
                        for curve in trial.curves.iter().filter(|c| c.id >= first_new) {
                            let points: Vec<Pos2> = curve_outline(&trial, &curve.kind).iter().filter_map(|p| screen(*p)).collect();
                            if curve.construction {
                                painter.extend(egui::Shape::dashed_line(&points, Stroke::new(1.0, theme::accent().gamma_multiply(0.6)), 7.0, 4.0));
                            } else {
                                painter.line(points, preview);
                            }
                        }
                        let round2 = |v: f64| format_value((v * 100.0).round() / 100.0);
                        let from = self.clicks[0].at;
                        note = match self.tool {
                            Tool::Line | Tool::Centerline => round2(length(sub(here.at, from))),
                            Tool::Rectangle => format!("{} × {}", round2((here.at[0] - from[0]).abs()), round2((here.at[1] - from[1]).abs())),
                            Tool::CenterRectangle => format!("{} × {}", round2((here.at[0] - from[0]).abs() * 2.0), round2((here.at[1] - from[1]).abs() * 2.0)),
                            Tool::Circle => format!("Ø {}", round2(length(sub(here.at, from)) * 2.0)),
                            Tool::Polygon => format!("Ø {}", round2(length(sub(here.at, from)) * 2.0)),
                            Tool::Arc => format!("R {}", round2(length(sub(self.clicks[1].at, from)))),
                            Tool::Slot => {
                                let n = perp(unit(sub(self.clicks[1].at, from)));
                                format!("{} wide", round2(dot(sub(here.at, from), n).abs() * 2.0))
                            }
                            _ => trial.curves.iter().filter(|c| c.id >= first_new).find_map(|c| trial.radius(c.id)).map(|r| format!("R {}", round2(r))).unwrap_or_default(),
                        };
                    }
                } else if let Some(last) = self.clicks.last().and_then(|a| screen(a.at)) {
                    // Not enough clicks for the shape yet: a guide from the last click.
                    painter.extend(egui::Shape::dashed_line(&[last, cursor], Stroke::new(1.0, theme::accent().gamma_multiply(0.6)), 5.0, 4.0));
                }
                if let Some(relation) = inferred {
                    let text = if relation == Relation::Horizontal { "Horizontal" } else { "Vertical" };
                    painter.text(cursor + egui::vec2(14.0, -14.0), Align2::LEFT_BOTTOM, text, FontId::proportional(11.5), theme::good());
                }
                if !note.is_empty() {
                    painter.text(cursor + egui::vec2(14.0, 14.0), Align2::LEFT_TOP, note, FontId::proportional(11.5), theme::muted());
                }
                for click in &self.clicks {
                    if let Some(s) = screen(click.at) {
                        painter.circle_filled(s, 3.2, theme::accent());
                    }
                }
            }
        }
        labels
    }

    /// Show the value box for the dimension being edited. Call after `ui`.
    pub fn dim_editor(&mut self, ctx: &egui::Context) {
        let Some(edit) = &mut self.dim_edit else { return };
        let Some((_, rect)) = self.labels.iter().find(|(id, _)| *id == edit.constraint).copied() else { return };
        let mut submit = false;
        egui::Area::new(egui::Id::unique("dimension editor")).order(egui::Order::Foreground).pivot(Align2::CENTER_CENTER).fixed_pos(rect.center()).show(ctx, |ui| {
            egui::Frame::new().fill(theme::raised()).stroke(Stroke::new(1.5, theme::accent())).corner_radius(6).inner_margin(2).show(ui, |ui| {
                let response = ui.add(egui::TextEdit::singleline(&mut edit.text).desired_width(76.0).frame(egui::Frame::NONE).margin(egui::vec2(6.0, 4.0)));
                if edit.needs_focus {
                    // The box is laid out invisibly on its first frame and cannot take focus
                    // then, so keep asking until it has it. Start with the value selected,
                    // so typing replaces it.
                    response.request_focus();
                    ui.ctx().request_repaint();
                    if response.has_focus() {
                        edit.needs_focus = false;
                        let mut state = egui::TextEdit::load_state(ui.ctx(), response.id).unwrap_or_default();
                        let end = egui::text::CCursor::new(edit.text.chars().count());
                        state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
                        state.store(ui.ctx(), response.id);
                    }
                }
                if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    submit = true;
                }
            });
        });
        if submit {
            self.apply_dim_edit();
        }
    }

    /// How to draw a dimension. `label` is the stored offset of its value from the
    /// middle of what it measures; without one a sensible place is chosen.
    fn dimension_layout(&self, kind: &K, label: Option<V2>, gap: f64) -> Option<DimensionLayout> {
        let g = &self.geo;
        let anchor = self.dim_anchor(kind)?;
        let at = label.map(|l| add(anchor, l));
        // A straight dimension between two points, measured along `u`.
        let linear = |pa: V2, pb: V2, u: V2, at: V2, text: String| {
            let (ta, tb) = (dot(sub(pa, at), u), dot(sub(pb, at), u));
            let (qa, qb) = (add(at, mul(u, ta)), add(at, mul(u, tb)));
            let (lo, hi) = (ta.min(tb).min(0.0), ta.max(tb).max(0.0));
            let out = if ta < tb { -1.0 } else { 1.0 };
            DimensionLayout { extension: vec![[pa, qa], [pb, qb]], line: vec![add(at, mul(u, lo)), add(at, mul(u, hi))], arrows: vec![(qa, mul(u, out)), (qb, mul(u, -out))], label: at, text }
        };
        match kind {
            K::Distance { a, b, value } => {
                let (pa, pb) = (g.point(*a)?, g.point(*b)?);
                let u = unit(sub(pb, pa));
                Some(linear(pa, pb, u, at.unwrap_or_else(|| add(anchor, mul(perp(u), gap))), format_value(*value)))
            }
            K::HorizontalDistance { a, b, value } => {
                let (pa, pb) = (g.point(*a)?, g.point(*b)?);
                Some(linear(pa, pb, [1.0, 0.0], at.unwrap_or([anchor[0], pa[1].max(pb[1]) + gap]), format_value(*value)))
            }
            K::VerticalDistance { a, b, value } => {
                let (pa, pb) = (g.point(*a)?, g.point(*b)?);
                Some(linear(pa, pb, [0.0, 1.0], at.unwrap_or([pa[0].max(pb[0]) + gap, anchor[1]]), format_value(*value)))
            }
            K::PointLineDistance { point, line, value } => {
                let p = g.point(*point)?;
                let (a, b) = self.line_ends(*line)?;
                let d = unit(sub(b, a));
                let foot = add(a, mul(d, dot(sub(p, a), d)));
                let u = if length(sub(foot, p)) < 1e-9 { perp(d) } else { unit(sub(foot, p)) };
                Some(linear(p, foot, u, at.unwrap_or(anchor), format_value(*value)))
            }
            K::Radius { circle, value } | K::Diameter { circle, value } => {
                let r = g.radius(*circle)?;
                let at = at.unwrap_or_else(|| add(anchor, mul([std::f64::consts::FRAC_1_SQRT_2; 2], r + gap * 0.9)));
                let dir = unit(sub(at, anchor));
                let rim = add(anchor, mul(dir, r));
                let diameter = matches!(kind, K::Diameter { .. });
                let far = sub(anchor, mul(dir, r));
                let reach = length(sub(at, anchor));
                let mut line = vec![if diameter { far } else { anchor }, if reach > r { at } else { rim }];
                let mut arrows = vec![(rim, if reach > r { mul(dir, -1.0) } else { dir })];
                if diameter {
                    arrows.push((far, if reach > r { dir } else { mul(dir, -1.0) }));
                    if reach > r {
                        line[0] = sub(far, mul(dir, gap * 0.5));
                    }
                }
                Some(DimensionLayout { extension: vec![], line, arrows, label: at, text: format!("{}{}", if diameter { "Ø" } else { "R" }, format_value(*value)) })
            }
            K::Angle { a, b, value } => {
                let ((a1, a2), (b1, b2)) = (self.line_ends(*a)?, self.line_ends(*b)?);
                let (mut d1, mut d2) = (unit(sub(a2, a1)), unit(sub(b2, b1)));
                let at = at.unwrap_or_else(|| add(anchor, mul(unit(add(d1, d2)), gap * 2.5)));
                // The same angle sits in the opposite corner too; use whichever the value is nearer.
                if dot(sub(at, anchor), add(d1, d2)) < 0.0 {
                    (d1, d2) = (mul(d1, -1.0), mul(d2, -1.0));
                }
                let radius = length(sub(at, anchor)).max(gap * 0.5);
                let sweep = cross(d1, d2).atan2(dot(d1, d2));
                let start = angle_of(d1);
                let on_arc = |t: f64| add(anchor, [radius * (start + sweep * t).cos(), radius * (start + sweep * t).sin()]);
                let line: Vec<V2> = (0..=32).map(|k| on_arc(k as f64 / 32.0)).collect();
                let turn = if sweep < 0.0 { -1.0 } else { 1.0 };
                let arrows = vec![(on_arc(0.0), mul(perp(d1), -turn)), (on_arc(1.0), mul(perp(d2), turn))];
                Some(DimensionLayout { extension: vec![], line, arrows, label: at, text: format!("{}°", format_value(*value)) })
            }
            _ => None,
        }
    }

    /// Where a relation's badge sits and what it says.
    fn relation_badge(&self, kind: &K) -> Option<(V2, &'static str)> {
        let g = &self.geo;
        // A third of the way along: the middle belongs to the line's dimension.
        let mid = |line: Id| -> Option<V2> { self.line_ends(line).map(|(a, b)| add(a, mul(sub(b, a), 0.3))) };
        Some(match kind {
            K::Horizontal { line } => (mid(*line)?, "H"),
            K::Vertical { line } => (mid(*line)?, "V"),
            K::HorizontalPoints { a, .. } => (g.point(*a)?, "H"),
            K::VerticalPoints { a, .. } => (g.point(*a)?, "V"),
            K::Parallel { a, .. } => (mid(*a)?, "//"),
            K::Perpendicular { a, .. } => (mid(*a)?, "90°"),
            K::EqualLength { b, .. } => (mid(*b)?, "="),
            K::EqualRadius { a, .. } => match g.curve(*a)?.kind {
                CurveKind::Circle { center, .. } | CurveKind::Arc { center, .. } => (g.point(center)?, "="),
                _ => return None,
            },
            K::Tangent { line, circle } => {
                // Where the line touches: the foot of the centre on the line.
                let (a, b) = self.line_ends(*line)?;
                let c = match g.curve(*circle)?.kind {
                    CurveKind::Circle { center, .. } | CurveKind::Arc { center, .. } => g.point(center)?,
                    _ => return None,
                };
                let d = unit(sub(b, a));
                (add(a, mul(d, dot(sub(c, a), d))), "T")
            }
            K::Midpoint { point, .. } => (g.point(*point)?, "M"),
            K::Symmetric { b, .. } => (g.point(*b)?, "S"),
            K::PointOnLine { point, .. } | K::PointOnCircle { point, .. } => (g.point(*point)?, "on"),
            K::Coincident { a, .. } => (g.point(*a)?, "C"),
            K::Fixed { point } => (g.point(*point)?, "F"),
            _ => return None,
        })
    }

    /// Select with a box: dragged left to right, what lies wholly inside it;
    /// right to left, everything it touches.
    fn select_in_box(&mut self, start: Pos2, end: Pos2, add: bool, camera: &Camera, rect: Rect) {
        let band = Rect::from_two_pos(start, end);
        if band.width() < 3.0 && band.height() < 3.0 {
            return;
        }
        let touching = end.x < start.x;
        let mut picked = vec![];
        for curve in &self.geo.curves {
            let outline: Vec<Pos2> = self.outline(&curve.kind).iter().filter_map(|p| self.to_screen(*p, camera, rect)).collect();
            let inside = outline.iter().filter(|p| band.contains(**p)).count();
            // Does a piece of the curve pass through the box? Clip each piece to it and see if anything is left.
            let crosses = |a: Pos2, b: Pos2| {
                let (mut t0, mut t1) = (0.0f32, 1.0f32);
                let d = b - a;
                for (p, q) in [(-d.x, a.x - band.left()), (d.x, band.right() - a.x), (-d.y, a.y - band.top()), (d.y, band.bottom() - a.y)] {
                    if p.abs() < 1e-9 {
                        if q < 0.0 {
                            return false;
                        }
                    } else if p < 0.0 {
                        t0 = t0.max(q / p);
                    } else {
                        t1 = t1.min(q / p);
                    }
                }
                t0 <= t1
            };
            if !outline.is_empty() && (inside == outline.len() || (touching && outline.windows(2).any(|w| crosses(w[0], w[1])))) {
                picked.push(Pick::Curve(curve.id));
            }
        }
        for point in &self.geo.points {
            if self.to_screen(point.at, camera, rect).is_some_and(|s| band.contains(s)) {
                picked.push(Pick::Point(point.id));
            }
        }
        if !add {
            self.selection.clear();
        }
        for pick in picked {
            if !self.selection.contains(&pick) {
                self.selection.push(pick);
            }
        }
    }

    // --- trim -----------------------------------------------------------------

    /// Where curve `a` crosses curve `b`.
    fn crossings(&self, a: &Curve, b: &Curve) -> Vec<V2> {
        // A curve as a segment, or as a centre, radius and (for an arc) start angle and sweep.
        enum Shape {
            Seg(V2, V2),
            Round(V2, f64, Option<(f64, f64)>),
        }
        let shape = |c: &Curve| -> Option<Shape> {
            Some(match c.kind {
                CurveKind::Line { a, b } => Shape::Seg(self.geo.point(a)?, self.geo.point(b)?),
                CurveKind::Circle { center, radius } => Shape::Round(self.geo.point(center)?, radius, None),
                CurveKind::Arc { center, start, end } => {
                    let (c, s, e) = (self.geo.point(center)?, self.geo.point(start)?, self.geo.point(end)?);
                    let a0 = angle_of(sub(s, c));
                    Shape::Round(c, length(sub(s, c)), Some((a0, (angle_of(sub(e, c)) - a0).rem_euclid(TAU))))
                }
                _ => return None,
            })
        };
        let on = |s: &Shape, p: V2| match s {
            Shape::Seg(a, b) => {
                let d = sub(*b, *a);
                let t = dot(sub(p, *a), d) / dot(d, d).max(1e-18);
                (-1e-9..=1.0 + 1e-9).contains(&t)
            }
            Shape::Round(_, _, None) => true,
            Shape::Round(c, _, Some((a0, sweep))) => (angle_of(sub(p, *c)) - a0).rem_euclid(TAU) <= sweep + 1e-9,
        };
        let line_circle = |a: V2, b: V2, c: V2, r: f64| -> Vec<V2> {
            let d = unit(sub(b, a));
            let foot = add(a, mul(d, dot(sub(c, a), d)));
            let h2 = r * r - dot(sub(foot, c), sub(foot, c));
            if h2 < -1e-12 {
                vec![]
            } else if h2 < 1e-12 {
                vec![foot]
            } else {
                vec![add(foot, mul(d, h2.sqrt())), sub(foot, mul(d, h2.sqrt()))]
            }
        };
        let (Some(sa), Some(sb)) = (shape(a), shape(b)) else { return vec![] };
        let raw: Vec<V2> = match (&sa, &sb) {
            (Shape::Seg(p, q), Shape::Seg(u, w)) => {
                let (d1, d2) = (sub(*q, *p), sub(*w, *u));
                let denom = cross(d1, d2);
                if denom.abs() < 1e-12 {
                    vec![]
                } else {
                    vec![add(*p, mul(d1, cross(sub(*u, *p), d2) / denom))]
                }
            }
            (Shape::Seg(p, q), Shape::Round(c, r, _)) | (Shape::Round(c, r, _), Shape::Seg(p, q)) => line_circle(*p, *q, *c, *r),
            (Shape::Round(c1, r1, _), Shape::Round(c2, r2, _)) => {
                let d = length(sub(*c2, *c1));
                if d < 1e-12 || d > r1 + r2 + 1e-12 || d < (r1 - r2).abs() - 1e-12 {
                    vec![]
                } else {
                    // The common chord is a line square to the line of centres.
                    let along = (d * d + r1 * r1 - r2 * r2) / (2.0 * d);
                    let u = unit(sub(*c2, *c1));
                    let base = add(*c1, mul(u, along));
                    line_circle(base, add(base, perp(u)), *c1, *r1)
                }
            }
        };
        raw.into_iter().filter(|p| on(&sa, *p) && on(&sb, *p)).collect()
    }

    /// Cut away the piece of `curve` under `click`, back to where it crosses its neighbours.
    /// A piece with nothing crossing it is removed whole.
    pub fn trim_at(&mut self, curve: Id, click: V2) {
        if matches!(self.geo.curve(curve).map(|c| &c.kind), Some(CurveKind::Spline { .. } | CurveKind::Ellipse { .. })) {
            self.message = Some("Splines and ellipses cannot be trimmed yet.".into());
            return;
        }
        let before = self.geo.clone();
        // Keep the cut ends on what they were cut against, unless that fights the other relations.
        for attach in [true, false] {
            self.geo = before.clone();
            self.trim_geometry(curve, click, attach);
            tidy(&mut self.geo);
            if self.commit(before.clone(), "") {
                return;
            }
        }
        self.message = Some("That piece could not be cut away without breaking the relations in the sketch.".into());
    }

    fn trim_geometry(&mut self, id: Id, click: V2, attach: bool) {
        let Some(target) = self.geo.curve(id).cloned() else { return };
        // Where along the target a point is: 0 to 1 along a line, the angle turned from the start on an arc or circle.
        let center = match target.kind {
            CurveKind::Circle { center, .. } | CurveKind::Arc { center, .. } => self.geo.point(center),
            _ => None,
        };
        let (start_angle, sweep) = match target.kind {
            CurveKind::Arc { center, start, end } => {
                let (Some(c), Some(s), Some(e)) = (self.geo.point(center), self.geo.point(start), self.geo.point(end)) else { return };
                let a0 = angle_of(sub(s, c));
                (a0, (angle_of(sub(e, c)) - a0).rem_euclid(TAU))
            }
            _ => (0.0, TAU),
        };
        let ends = self.line_ends(id);
        let along = |p: V2| match (ends, center) {
            (Some((a, b)), _) => dot(sub(p, a), sub(b, a)) / dot(sub(b, a), sub(b, a)).max(1e-18),
            (None, Some(c)) => (angle_of(sub(p, c)) - start_angle).rem_euclid(TAU),
            _ => 0.0,
        };
        let span = if ends.is_some() { 1.0 } else { sweep };
        let mut cuts: Vec<(f64, V2, Id)> = vec![];
        for other in self.geo.curves.iter().filter(|c| c.id != id) {
            for p in self.crossings(&target, other) {
                let t = along(p);
                // Touching at an end is a joint, not a crossing.
                let at_end = !matches!(target.kind, CurveKind::Circle { .. }) && (t < 1e-6 * span.max(1.0) || t > span - 1e-6 * span.max(1.0));
                if !at_end && !cuts.iter().any(|c| (c.0 - t).abs() < 1e-9) {
                    cuts.push((t, p, other.id));
                }
            }
        }
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let at = along(click);
        let below = cuts.iter().rev().find(|c| c.0 < at).copied();
        let above = cuts.iter().find(|c| c.0 > at).copied();
        let g = &mut self.geo;
        // A new end point at a cut, tied to the curve it was cut against.
        let end_at = |g: &mut SketchGeometry, cut: (f64, V2, Id)| -> Id {
            let point = new_point(g, cut.1);
            if attach {
                match g.curve(cut.2).map(|c| c.kind.clone()) {
                    Some(CurveKind::Line { .. }) => drop(new_constraint(g, K::PointOnLine { point, line: cut.2 })),
                    Some(_) => drop(new_constraint(g, K::PointOnCircle { point, circle: cut.2 })),
                    None => {}
                }
            }
            point
        };
        match target.kind {
            CurveKind::Circle { center, .. } => {
                if cuts.len() < 2 {
                    g.curves.retain(|c| c.id != id);
                    return;
                }
                // The clicked piece runs from the cut before the click round to the next one; the rest stays, as an arc.
                let from = below.unwrap_or(cuts[cuts.len() - 1]);
                let to = above.unwrap_or(cuts[0]);
                let (start, end) = (end_at(g, to), end_at(g, from));
                if let Some(c) = g.curves.iter_mut().find(|c| c.id == id) {
                    c.kind = CurveKind::Arc { center, start, end };
                }
            }
            CurveKind::Line { a, b } => match (below, above) {
                (None, None) => g.curves.retain(|c| c.id != id),
                (None, Some(cut)) => {
                    let p = end_at(g, cut);
                    g.curves.iter_mut().filter(|c| c.id == id).for_each(|c| c.kind = CurveKind::Line { a: p, b });
                }
                (Some(cut), None) => {
                    let p = end_at(g, cut);
                    g.curves.iter_mut().filter(|c| c.id == id).for_each(|c| c.kind = CurveKind::Line { a, b: p });
                }
                (Some(low), Some(high)) => {
                    let (p, q) = (end_at(g, low), end_at(g, high));
                    g.curves.iter_mut().filter(|c| c.id == id).for_each(|c| c.kind = CurveKind::Line { a, b: p });
                    let rest = new_curve(g, CurveKind::Line { a: q, b }, target.construction);
                    // The far piece keeps the direction the whole line had.
                    for kind in g.constraints.iter().map(|c| c.kind.clone()).collect::<Vec<_>>() {
                        match kind {
                            K::Horizontal { line } if line == id => drop(new_constraint(g, K::Horizontal { line: rest })),
                            K::Vertical { line } if line == id => drop(new_constraint(g, K::Vertical { line: rest })),
                            _ => {}
                        }
                    }
                }
            },
            CurveKind::Arc { center, start, end } => match (below, above) {
                (None, None) => g.curves.retain(|c| c.id != id),
                (None, Some(cut)) => {
                    let p = end_at(g, cut);
                    g.curves.iter_mut().filter(|c| c.id == id).for_each(|c| c.kind = CurveKind::Arc { center, start: p, end });
                }
                (Some(cut), None) => {
                    let p = end_at(g, cut);
                    g.curves.iter_mut().filter(|c| c.id == id).for_each(|c| c.kind = CurveKind::Arc { center, start, end: p });
                }
                (Some(low), Some(high)) => {
                    let (p, q) = (end_at(g, low), end_at(g, high));
                    g.curves.iter_mut().filter(|c| c.id == id).for_each(|c| c.kind = CurveKind::Arc { center, start, end: p });
                    let rest = new_curve(g, CurveKind::Arc { center, start: q, end }, target.construction);
                    new_constraint(g, K::EqualRadius { a: id, b: rest });
                }
            },
            _ => {}
        }
    }

    // --- fillet, mirror, pattern ----------------------------------------------

    /// Round the corner at `corner`, where exactly two lines must meet.
    pub fn fillet_corner(&mut self, corner: Id) {
        let lines: Vec<(Id, Id)> = self
            .geo
            .curves
            .iter()
            // Construction lines are guides, not part of the outline: they do not count.
            .filter(|c| !c.construction)
            .filter_map(|c| match c.kind {
                CurveKind::Line { a, b } if a == corner => Some((c.id, b)),
                CurveKind::Line { a, b } if b == corner => Some((c.id, a)),
                _ => None,
            })
            .collect();
        let meeting = self.geo.curves.iter().filter(|c| !c.construction && curve_points(&c.kind).contains(&corner)).count();
        if lines.len() != 2 || meeting != 2 {
            self.message = Some("A fillet needs a corner where exactly two lines meet (construction lines are not counted).".into());
            return;
        }
        let r = self.fillet_radius;
        let (Some(p), Some(a), Some(b)) = (self.geo.point(corner), self.geo.point(lines[0].1), self.geo.point(lines[1].1)) else { return };
        let (u1, u2) = (unit(sub(a, p)), unit(sub(b, p)));
        let theta = dot(u1, u2).clamp(-1.0, 1.0).acos();
        if theta < 1e-3 || theta > std::f64::consts::PI - 1e-3 {
            self.message = Some("These two lines run straight into each other, so there is no corner to round.".into());
            return;
        }
        let reach = r / (theta / 2.0).tan();
        if reach > length(sub(a, p)) - 1e-6 || reach > length(sub(b, p)) - 1e-6 {
            self.message = Some(format!("A radius of {} is too large for this corner.", format_value(r)));
            return;
        }
        let before = self.geo.clone();
        let (t1, t2) = (add(p, mul(u1, reach)), add(p, mul(u2, reach)));
        let c = add(p, mul(unit(add(u1, u2)), r / (theta / 2.0).sin()));
        let g = &mut self.geo;
        let (i1, i2, ic) = (new_point(g, t1), new_point(g, t2), new_point(g, c));
        // Each line now stops where the arc begins.
        for ((line, _), stop) in lines.iter().zip([i1, i2]) {
            if let Some(CurveKind::Line { a, b }) = g.curves.iter_mut().find(|c| c.id == *line).map(|c| &mut c.kind) {
                if *a == corner {
                    *a = stop;
                } else {
                    *b = stop;
                }
            }
        }
        let (start, end) = if cross(sub(t1, c), sub(t2, c)) > 0.0 { (i1, i2) } else { (i2, i1) };
        let arc = new_curve(g, CurveKind::Arc { center: ic, start, end }, false);
        new_constraint(g, K::Tangent { line: lines[0].0, circle: arc });
        new_constraint(g, K::Tangent { line: lines[1].0, circle: arc });
        new_constraint(g, K::Radius { circle: arc, value: r });
        // Anything that was tied to the sharp corner stays tied to where the lines would meet.
        // (A construction line ending at the corner keeps it too.)
        if corner == ORIGIN || g.constraints.iter().any(|k| refs(&k.kind).0.contains(&corner)) || g.curves.iter().any(|c| curve_points(&c.kind).contains(&corner)) {
            new_constraint(g, K::PointOnLine { point: corner, line: lines[0].0 });
            new_constraint(g, K::PointOnLine { point: corner, line: lines[1].0 });
        }
        tidy(&mut self.geo);
        self.commit(before, "That fillet conflicts with the relations already in the sketch.");
    }

    /// Cut the corner at `corner` off with a straight line, the same distance along both lines.
    pub fn chamfer_corner(&mut self, corner: Id) {
        let lines: Vec<(Id, Id)> = self
            .geo
            .curves
            .iter()
            // Construction lines are guides, not part of the outline: they do not count.
            .filter(|c| !c.construction)
            .filter_map(|c| match c.kind {
                CurveKind::Line { a, b } if a == corner => Some((c.id, b)),
                CurveKind::Line { a, b } if b == corner => Some((c.id, a)),
                _ => None,
            })
            .collect();
        let meeting = self.geo.curves.iter().filter(|c| !c.construction && curve_points(&c.kind).contains(&corner)).count();
        if lines.len() != 2 || meeting != 2 {
            self.message = Some("A chamfer needs a corner where exactly two lines meet (construction lines are not counted).".into());
            return;
        }
        let d = self.chamfer_distance;
        let (Some(p), Some(a), Some(b)) = (self.geo.point(corner), self.geo.point(lines[0].1), self.geo.point(lines[1].1)) else { return };
        if d > length(sub(a, p)) - 1e-6 || d > length(sub(b, p)) - 1e-6 {
            self.message = Some(format!("A distance of {} is too large for this corner.", format_value(d)));
            return;
        }
        let before = self.geo.clone();
        let g = &mut self.geo;
        let ends = [new_point(g, add(p, mul(unit(sub(a, p)), d))), new_point(g, add(p, mul(unit(sub(b, p)), d)))];
        for ((line, _), stop) in lines.iter().zip(ends) {
            if let Some(CurveKind::Line { a, b }) = g.curves.iter_mut().find(|c| c.id == *line).map(|c| &mut c.kind) {
                if *a == corner {
                    *a = stop;
                } else {
                    *b = stop;
                }
            }
        }
        new_curve(g, CurveKind::Line { a: ends[0], b: ends[1] }, false);
        // The sharp corner stays as a point where the two lines would meet, and
        // the chamfer is measured from it, so it can be changed like any dimension.
        for ((line, _), end) in lines.iter().zip(ends) {
            new_constraint(g, K::PointOnLine { point: corner, line: *line });
            new_constraint(g, K::Distance { a: corner, b: end, value: d });
        }
        self.commit(before, "That chamfer conflicts with the relations already in the sketch.");
    }

    /// The line to mirror across and the curves to mirror: a selected centerline
    /// is the mirror line; without one, the line selected last is.
    fn mirror_parts(&self) -> Option<(Id, Vec<Id>)> {
        let curves: Vec<Id> = self.selection.iter().filter_map(|p| if let Pick::Curve(id) = p { Some(*id) } else { None }).collect();
        let is_line = |id: &Id| self.line_ends(*id).is_some();
        let centerlines: Vec<Id> = curves.iter().copied().filter(|id| is_line(id) && self.geo.curve(*id).is_some_and(|c| c.construction)).collect();
        let axis = if centerlines.len() == 1 { centerlines[0] } else { *curves.last().filter(|id| is_line(id))? };
        let others: Vec<Id> = curves.into_iter().filter(|id| *id != axis).collect();
        (!others.is_empty()).then_some((axis, others))
    }
    pub fn can_mirror(&self) -> bool {
        self.mirror_parts().is_some()
    }
    /// Add mirror images of the selected curves, tied to the originals so they stay mirrored.
    pub fn mirror_selection(&mut self) {
        let Some((axis, sources)) = self.mirror_parts() else {
            self.message = Some("Select what to mirror and a line to mirror across.".into());
            return;
        };
        let Some((a, b)) = self.line_ends(axis) else { return };
        let d = unit(sub(b, a));
        let before = self.geo.clone();
        let mut twin: std::collections::HashMap<Id, Id> = std::collections::HashMap::new();
        let mut added = vec![];
        for source in sources {
            let Some(curve) = self.geo.curve(source).cloned() else { continue };
            let mut image = |g: &mut SketchGeometry, id: Id| -> Id {
                if let Some(t) = twin.get(&id) {
                    return *t;
                }
                let v = sub(g.point(id).unwrap_or([0.0, 0.0]), a);
                let t = if cross(v, d).abs() < 1e-9 {
                    id // on the mirror line: it is its own image
                } else {
                    let t = new_point(g, add(a, sub(mul(d, 2.0 * dot(v, d)), v)));
                    new_constraint(g, K::Symmetric { a: id, b: t, line: axis });
                    t
                };
                twin.insert(id, t);
                t
            };
            let g = &mut self.geo;
            let kind = match curve.kind {
                CurveKind::Line { a, b } => CurveKind::Line { a: image(g, a), b: image(g, b) },
                CurveKind::Circle { center, radius } => CurveKind::Circle { center: image(g, center), radius },
                // A mirror image turns the other way, so the ends swap.
                CurveKind::Arc { center, start, end } => CurveKind::Arc { center: image(g, center), start: image(g, end), end: image(g, start) },
                CurveKind::Spline { ref points } => CurveKind::Spline { points: points.iter().map(|p| image(g, *p)).collect() },
                CurveKind::Ellipse { center, major, minor } => CurveKind::Ellipse { center: image(g, center), major: image(g, major), minor: image(g, minor) },
            };
            let round = matches!(kind, CurveKind::Circle { .. });
            let copy = new_curve(g, kind, curve.construction);
            if round {
                new_constraint(g, K::EqualRadius { a: source, b: copy });
            }
            added.push(Pick::Curve(copy));
        }
        if self.commit(before, "The mirrored copy conflicts with relations already in the sketch.") {
            self.selection = added;
        }
    }

    pub fn can_pattern(&self) -> bool {
        self.has_curve_selected()
    }
    /// Begin setting up a pattern of the selected curves. A selected point becomes the centre of a circular one.
    pub fn start_pattern(&mut self, kind: PatternKind) {
        let source: Vec<Id> = self.selection.iter().filter_map(|p| if let Pick::Curve(id) = p { Some(*id) } else { None }).collect();
        if source.is_empty() {
            self.message = Some("Select the curves to copy first.".into());
            return;
        }
        let center = self.selection.iter().find_map(|p| if let Pick::Point(id) = p { self.geo.point(*id).map(|at| Anchor { id: Some(*id), at, on: Attach::None }) } else { None }).unwrap_or(Anchor { id: Some(ORIGIN), at: [0.0, 0.0], on: Attach::None });
        // A first guess at the spacing: one and a half times the width of what is copied.
        let xs: Vec<f64> = source.iter().filter_map(|id| self.geo.curve(*id)).flat_map(|c| curve_outline(&self.geo, &c.kind)).map(|p| p[0]).collect();
        let width = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max) - xs.iter().copied().fold(f64::INFINITY, f64::min);
        let spacing = if width.is_finite() && width > 1e-6 { (width * 1.5).ceil() } else { 20.0 };
        self.tool = Tool::Select;
        self.clicks.clear();
        self.dim_target = None;
        let spacing = if kind == PatternKind::Offset { 5.0 } else { spacing };
        self.pattern = Some(Pattern { kind, count: if kind == PatternKind::Linear { 3 } else { 6 }, spacing, angle: 0.0, total: 360.0, source, center });
    }
    pub fn apply_pattern(&mut self) {
        let Some(pattern) = self.pattern.take() else { return };
        let before = self.geo.clone();
        let added = build_pattern(&mut self.geo, &pattern);
        if self.commit(before, "The copies conflict with relations already in the sketch.") {
            self.selection = added.into_iter().map(Pick::Curve).collect();
        }
    }

    /// Settings for the tool in use, shown at the top of the side panel. Returns whether there were any.
    pub fn options_panel(&mut self, ui: &mut egui::Ui) -> bool {
        let number = |ui: &mut egui::Ui, label: &str, value: &mut f64, suffix: &str, range: std::ops::RangeInclusive<f64>| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).color(theme::muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(egui::DragValue::new(value).speed(0.25).range(range).custom_formatter(|v, _| format_value(v)).custom_parser(parse_value).suffix(suffix).min_size(egui::vec2(96.0, theme::HIT)));
                });
            });
        };
        let whole = |ui: &mut egui::Ui, label: &str, value: &mut usize, range: std::ops::RangeInclusive<usize>| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).color(theme::muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(egui::DragValue::new(value).speed(0.08).range(range).min_size(egui::vec2(96.0, theme::HIT)));
                });
            });
        };
        let mut decision = None;
        if let Some(pattern) = &mut self.pattern {
            ui.label(RichText::new(match pattern.kind {
                PatternKind::Linear => "Linear pattern",
                PatternKind::Circular => "Circular pattern",
                PatternKind::Offset => "Offset",
            }).strong());
            ui.add_space(2.0);
            if pattern.kind != PatternKind::Offset {
                whole(ui, "Count, with the original", &mut pattern.count, 2..=200);
            }
            match pattern.kind {
                PatternKind::Offset => {
                    let mut distance = pattern.spacing.abs();
                    number(ui, "Distance", &mut distance, " mm", 0.001..=1.0e6);
                    pattern.spacing = distance * pattern.spacing.signum();
                    if ui.button(format!("{}  Other side", icon::ARROWS_DOWN_UP)).clicked() {
                        pattern.spacing = -pattern.spacing;
                    }
                }
                PatternKind::Linear => {
                    number(ui, "Spacing", &mut pattern.spacing, " mm", 0.001..=1.0e6);
                    number(ui, "Direction", &mut pattern.angle, "°", -360.0..=360.0);
                }
                PatternKind::Circular => {
                    number(ui, "Spread over", &mut pattern.total, "°", 1.0..=360.0);
                    ui.label(RichText::new(if pattern.center.id == Some(ORIGIN) { "Around the origin. Select a point as well to turn around it instead." } else { "Around the selected point." }).size(11.5).color(theme::faint()));
                }
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(RichText::new(format!("{}  Add", icon::CHECK)).color(theme::on_accent())).fill(theme::accent())).on_hover_text("Add them to the sketch  (Enter)").clicked() {
                    decision = Some(true);
                }
                if ui.button("Cancel").on_hover_text("Esc").clicked() {
                    decision = Some(false);
                }
            });
            if ui.input(|i| i.key_pressed(egui::Key::Enter)) && !ui.ctx().egui_wants_keyboard_input() {
                decision = Some(true);
            }
        } else if self.tool == Tool::Polygon {
            ui.label(RichText::new("Polygon").strong());
            whole(ui, "Sides", &mut self.polygon_sides, 3..=40);
        } else if self.tool == Tool::Fillet {
            ui.label(RichText::new("Fillet").strong());
            number(ui, "Radius", &mut self.fillet_radius, " mm", 0.001..=1.0e6);
        } else if self.tool == Tool::Chamfer {
            ui.label(RichText::new("Chamfer").strong());
            number(ui, "Distance", &mut self.chamfer_distance, " mm", 0.001..=1.0e6);
        } else {
            return false;
        }
        match decision {
            Some(true) => self.apply_pattern(),
            Some(false) => self.pattern = None,
            None => {}
        }
        true
    }

    // --- side panel ----------------------------------------------------------

    /// Every dimension and relation in the sketch, or only those of the
    /// selection: point at one to see it, change a value, or remove it.
    pub fn constraints_panel(&mut self, ui: &mut egui::Ui) {
        self.highlight = None;
        let (lines, rounds, mut points) = self.selected_kinds();
        let curves: Vec<Id> = lines.into_iter().chain(rounds).collect();
        for id in &curves {
            if let Some(c) = self.geo.curve(*id) {
                points.extend(curve_points(&c.kind));
            }
        }
        let has_entities = !curves.is_empty() || !points.is_empty();
        let filtered = has_entities && !self.show_all;
        let rows: Vec<Constraint> = self
            .geo
            .constraints
            .iter()
            .filter(|c| {
                let (p, cv) = refs(&c.kind);
                !filtered || p.iter().any(|id| points.contains(id)) || cv.iter().any(|id| curves.contains(id))
            })
            .cloned()
            .collect();
        let (dimensions, relations): (Vec<&Constraint>, Vec<&Constraint>) = rows.iter().partition(|c| c.kind.value().is_some());

        if has_entities {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(if filtered { "Showing the selection only" } else { "Showing the whole sketch" }).size(12.0).color(theme::muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new(if filtered { "Show all" } else { "Selection only" }).size(12.0)).fill(Color32::TRANSPARENT)).clicked() {
                        self.show_all = !self.show_all;
                    }
                });
            });
        }

        let mut remove = None;
        let mut select = None;
        let header = |ui: &mut egui::Ui, title: &str, count: usize| {
            ui.add_space(12.0);
            ui.label(RichText::new(format!("{title}  {count}")).size(11.0).color(theme::faint()).strong());
            ui.add_space(2.0);
        };

        header(ui, "DIMENSIONS", dimensions.len());
        if dimensions.is_empty() {
            ui.label(RichText::new(if filtered { "None on the selection." } else { "None yet. Press D and click a line or circle." }).size(12.0).color(theme::faint()));
        }
        for c in dimensions {
            let (p, cv) = refs(&c.kind);
            // A dimension between the two ends of a line is that line's length.
            let whole_line = (p.len() == 2).then(|| self.geo.curves.iter().find(|l| matches!(l.kind, CurveKind::Line { a, b } if (a, b) == (p[0], p[1]) || (b, a) == (p[0], p[1])))).flatten();
            let about: Vec<String> = match whole_line {
                Some(line) => vec![self.name_of(Pick::Curve(line.id))],
                None => cv.iter().map(|id| self.name_of(Pick::Curve(*id))).chain(p.iter().map(|id| self.name_of(Pick::Point(*id)))).collect(),
            };
            let title = match (&c.kind, whole_line) {
                (K::Distance { .. }, Some(_)) => "Length",
                (kind, _) => kind_name(kind),
            };
            let selected = self.selection.contains(&Pick::Constraint(c.id));
            let background = ui.painter().add(egui::Shape::Noop);
            let row = ui
                .horizontal(|ui| {
                    ui.set_min_height(theme::HIT);
                    ui.add_space(6.0);
                    let name = ui.add(egui::Label::new(RichText::new(title).size(13.0)).selectable(false).sense(Sense::click()));
                    let detail = ui.add(egui::Label::new(RichText::new(about.join(" · ")).size(12.0).color(theme::faint())).selectable(false).truncate().sense(Sense::click()));
                    if name.clicked() || detail.clicked() {
                        select = Some(c.id);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new(icon::X).size(12.0).color(theme::muted())).frame(false)).on_hover_text("Remove this dimension").clicked() {
                            remove = Some(c.id);
                        }
                        let mut value = c.kind.value().unwrap_or(0.0);
                        let angle = matches!(c.kind, K::Angle { .. });
                        let field = ui.add(egui::DragValue::new(&mut value).speed(0.25).range(0.001..=if angle { 359.999 } else { 1.0e6 }).custom_formatter(|v, _| format_value(v)).custom_parser(parse_value).suffix(if angle { "°" } else { "" }).update_while_editing(false));
                        if field.changed() {
                            self.panel_set_value(c.id, value);
                        }
                        if field.drag_stopped() || field.lost_focus() {
                            self.flush_panel_edit();
                        }
                    });
                })
                .response;
            let hovered = ui.rect_contains_pointer(row.rect);
            if hovered {
                self.highlight = Some(c.id);
            }
            if selected || hovered {
                ui.painter().set(background, egui::Shape::rect_filled(row.rect, theme::RADIUS, if selected { theme::select().gamma_multiply(0.18) } else { theme::hover() }));
            }
        }

        header(ui, "RELATIONS", relations.len());
        if relations.is_empty() {
            ui.label(RichText::new(if filtered { "None on the selection." } else { "None yet. Select geometry, then add one above." }).size(12.0).color(theme::faint()));
        }
        for c in relations {
            let (p, cv) = refs(&c.kind);
            let about: Vec<String> = cv.iter().map(|id| self.name_of(Pick::Curve(*id))).chain(p.iter().map(|id| self.name_of(Pick::Point(*id)))).collect();
            let selected = self.selection.contains(&Pick::Constraint(c.id));
            let background = ui.painter().add(egui::Shape::Noop);
            let row = ui
                .horizontal(|ui| {
                    ui.set_min_height(theme::HIT - 2.0);
                    ui.add_space(6.0);
                    let glyph = self.relation_badge(&c.kind).map(|b| b.1).unwrap_or("·");
                    let (badge, _) = ui.allocate_exact_size(egui::vec2(22.0, 16.0), Sense::hover());
                    ui.painter().rect_filled(badge, 4.0, theme::good().gamma_multiply(0.22));
                    ui.painter().text(badge.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(10.5), theme::good());
                    let name = ui.add(egui::Label::new(RichText::new(kind_name(&c.kind)).size(13.0)).selectable(false).sense(Sense::click()));
                    let detail = ui.add(egui::Label::new(RichText::new(about.join(" · ")).size(12.0).color(theme::faint())).selectable(false).truncate().sense(Sense::click()));
                    if name.clicked() || detail.clicked() {
                        select = Some(c.id);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new(icon::X).size(12.0).color(theme::muted())).frame(false)).on_hover_text("Remove this relation").clicked() {
                            remove = Some(c.id);
                        }
                    });
                })
                .response;
            let hovered = ui.rect_contains_pointer(row.rect);
            if hovered {
                self.highlight = Some(c.id);
            }
            if selected || hovered {
                ui.painter().set(background, egui::Shape::rect_filled(row.rect, theme::RADIUS, if selected { theme::select().gamma_multiply(0.18) } else { theme::hover() }));
            }
        }

        if let Some(id) = select {
            self.tool = Tool::Select;
            self.clicks.clear();
            self.dim_target = None;
            self.selection = vec![Pick::Constraint(id)];
            self.show_all = true;
        }
        if let Some(id) = remove {
            self.delete_constraint(id);
        }
    }

    /// A spline-backed outline with an ellipse in it and an offset copy around it, for screenshots.
    pub fn demo_curves(&mut self) {
        let at = |x: f64, y: f64| Anchor { id: None, at: [x, y], on: Attach::None };
        let origin = Anchor { id: Some(ORIGIN), at: [0.0, 0.0], on: Attach::None };
        self.set_tool(Tool::Line);
        self.click_at(origin, None);
        self.click_at(at(60.0, 0.0), Some(Relation::Horizontal));
        self.escape();
        let tip = self.geo.points[0].id;
        self.set_tool(Tool::Spline);
        for click in [Anchor { id: Some(tip), at: [60.0, 0.0], on: Attach::None }, at(52.0, 22.0), at(30.0, 30.0), at(8.0, 22.0), origin] {
            self.click_at(click, None);
        }
        self.finish_spline(false);
        self.set_tool(Tool::Ellipse);
        for click in [at(30.0, 12.0), at(44.0, 12.0), at(30.0, 18.0)] {
            self.click_at(click, None);
        }
        self.set_tool(Tool::Select);
        self.selection = vec![Pick::Curve(self.geo.curves[0].id)];
        self.start_pattern(PatternKind::Offset);
    }

    pub fn demo_edit_dimension(&mut self) {
        if let Some(id) = self.geo.constraints.iter().find(|c| c.kind.value().is_some()).map(|c| c.id) {
            self.edit_dimension(id);
        }
    }
    pub fn demo_pattern(&mut self) {
        let circle = self.geo.curves.iter().find(|c| matches!(c.kind, CurveKind::Circle { .. }) && !c.construction).map(|c| c.id);
        self.selection = circle.into_iter().map(Pick::Curve).collect();
        self.start_pattern(PatternKind::Circular);
    }
    /// A filleted rectangle with a mirrored hole, for screenshots of a sketch on a face.
    pub fn demo_face_sketch(&mut self) {
        let at = |x: f64, y: f64| Anchor { id: None, at: [x, y], on: Attach::None };
        self.set_tool(Tool::Rectangle);
        self.click_at(at(8.0, 8.0), None);
        self.click_at(at(52.0, 32.0), None);
        let corner = self.geo.points[2].id;
        self.fillet_radius = 6.0;
        self.fillet_corner(corner);
        self.set_tool(Tool::Centerline);
        self.click_at(at(30.0, 4.0), None);
        self.click_at(at(30.0, 36.0), Some(Relation::Vertical));
        let axis = self.geo.curves.last().map(|c| c.id);
        self.set_tool(Tool::Circle);
        self.click_at(at(18.0, 20.0), None);
        self.click_at(at(22.0, 20.0), None);
        let circle = self.geo.curves.last().map(|c| c.id);
        self.set_tool(Tool::Select);
        self.selection = circle.into_iter().chain(axis).map(Pick::Curve).collect();
        self.mirror_selection();
        self.selection.clear();
    }

    /// A sketch that uses every kind of shape, for screenshots.
    pub fn demo_shapes(&mut self) {
        let at = |x: f64, y: f64| Anchor { id: None, at: [x, y], on: Attach::None };
        let origin = Anchor { id: Some(ORIGIN), at: [0.0, 0.0], on: Attach::None };
        fn draw(s: &mut SketchSession, tool: Tool, clicks: &[Anchor]) {
            s.set_tool(tool);
            for c in clicks {
                s.click_at(*c, None);
            }
        }
        draw(self, Tool::CenterRectangle, &[origin, at(60.0, 40.0)]);
        draw(self, Tool::Slot, &[at(-38.0, 22.0), at(-12.0, 22.0), at(-25.0, 29.0)]);
        draw(self, Tool::Polygon, &[at(32.0, 12.0), at(46.0, 12.0)]);
        draw(self, Tool::Circle, &[at(-30.0, -16.0), at(-20.0, -16.0)]);
        draw(self, Tool::Arc3, &[at(10.0, -28.0), at(44.0, -28.0), at(27.0, -12.0)]);
        let ends = [self.geo.points.iter().rev().nth(1).map(|p| p.id), self.geo.points.last().map(|p| p.id)];
        draw(self, Tool::Line, &[Anchor { id: ends[0], at: [10.0, -28.0], on: Attach::None }, Anchor { id: ends[1], at: [44.0, -28.0], on: Attach::None }]);
        self.set_tool(Tool::Dimension);
        let width = self.geo.curves.first().map(|c| c.id);
        let circle = self.geo.curves.iter().find(|c| matches!(c.kind, CurveKind::Circle { .. }) && !c.construction).map(|c| c.id);
        for (pick, cursor, value) in [(width.map(Pick::Curve), [0.0, 54.0], "120"), (self.geo.curves.get(1).map(|c| Pick::Curve(c.id)), [76.0, 0.0], "80"), (circle.map(Pick::Curve), [-10.0, -2.0], "20")] {
            self.dimension_click(pick, cursor);
            self.dimension_click(None, cursor);
            if let Some(edit) = &mut self.dim_edit {
                edit.text = value.into();
            }
            self.apply_dim_edit();
        }
        self.set_tool(Tool::Select);
    }
}

struct DimensionLayout {
    /// From the geometry out to the dimension line.
    extension: Vec<[V2; 2]>,
    /// The dimension line itself (an arc for angles).
    line: Vec<V2>,
    /// Arrowheads: where the tip is and which way it points.
    arrows: Vec<(V2, V2)>,
    label: V2,
    text: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session on the Front plane with a camera looking straight at it.
    fn session() -> (SketchSession, Camera, Rect) {
        let s = SketchSession::new(None, Plane::Xy, SketchGeometry::default()).unwrap();
        let mut camera = Camera::default();
        camera.rotation = glam::Quat::IDENTITY;
        camera.distance = 300.0;
        (s, camera, Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0)))
    }
    fn screen(s: &SketchSession, camera: &Camera, rect: Rect, p: V2) -> Pos2 {
        s.to_screen(p, camera, rect).unwrap()
    }
    fn at(x: f64, y: f64) -> Anchor {
        Anchor { id: None, at: [x, y], on: Attach::None }
    }
    const ORIGIN_CLICK: Anchor = Anchor { id: Some(ORIGIN), at: [0.0, 0.0], on: Attach::None };
    fn draw(s: &mut SketchSession, tool: Tool, clicks: &[Anchor]) {
        s.set_tool(tool);
        for c in clicks {
            s.click_at(*c, None);
        }
        assert!(s.message.is_none(), "{:?}", s.message);
    }
    fn profile_count(s: &SketchSession) -> usize {
        sketch::profiles(&s.finished_geometry()).unwrap().len()
    }

    #[test]
    fn screen_and_sketch_coordinates_round_trip() {
        let (s, camera, rect) = session();
        let p = s.from_screen(screen(&s, &camera, rect, [12.5, -7.25]), &camera, rect).unwrap();
        assert!((p[0] - 12.5).abs() < 1e-3 && (p[1] + 7.25).abs() < 1e-3, "{p:?}");
    }

    #[test]
    fn typed_values_can_be_sums() {
        assert_eq!(parse_value("60"), Some(60.0));
        assert_eq!(parse_value(" 12,5 "), Some(12.5));
        assert_eq!(parse_value("(60-8)/2"), Some(26.0));
        assert_eq!(parse_value("25.4*2"), Some(50.8));
        assert_eq!(parse_value("-3+10"), Some(7.0));
        assert_eq!(parse_value("12mm"), None);
        assert_eq!(parse_value("1/0"), None);
        assert_eq!(parse_value(""), None);
        assert_eq!(format_value(120.0), "120");
        assert_eq!(format_value(12.50), "12.5");
    }

    #[test]
    fn line_tool_draws_a_closed_outline_with_inferred_relations() {
        let (mut s, camera, rect) = session();
        s.set_tool(Tool::Line);
        // Start on the origin, go right (nearly level), up, and back to the start.
        for p in [[0.0, 0.0], [40.0, 0.4], [40.3, 30.0], [0.0, 0.0]] {
            let pos = screen(&s, &camera, rect, p);
            s.place(pos, &camera, rect);
        }
        assert_eq!(s.geo.curves.len(), 3);
        assert_eq!(s.geo.points.len(), 2, "the origin is reused, not duplicated");
        assert!(s.geo.constraints.iter().any(|c| matches!(c.kind, K::Horizontal { .. })));
        assert!(s.geo.constraints.iter().any(|c| matches!(c.kind, K::Vertical { .. })));
        assert!(s.clicks.is_empty(), "closing the outline ends the chain");
        assert_eq!(profile_count(&s), 1);
        s.undo();
        assert_eq!(s.geo.curves.len(), 2);
    }

    #[test]
    fn every_shape_tool_makes_a_closed_profile() {
        // (tool, clicks, curves it adds, degrees of freedom left)
        let cases: Vec<(Tool, Vec<Anchor>, usize, usize)> = vec![
            (Tool::Rectangle, vec![ORIGIN_CLICK, at(50.0, 30.0)], 4, 2),
            (Tool::CenterRectangle, vec![ORIGIN_CLICK, at(30.0, 20.0)], 6, 2),
            (Tool::Circle, vec![at(10.0, 10.0), at(15.0, 10.0)], 1, 3),
            (Tool::Circle3, vec![at(10.0, 0.0), at(0.0, 10.0), at(-10.0, 0.0)], 1, 3),
            (Tool::Polygon, vec![at(5.0, 5.0), at(25.0, 5.0)], 7, 4),
            (Tool::Slot, vec![at(0.0, 10.0), at(40.0, 10.0), at(20.0, 16.0)], 5, 5),
        ];
        for (tool, clicks, curves, dof) in cases {
            let (mut s, _, _) = session();
            draw(&mut s, tool, &clicks);
            assert_eq!(s.geo.curves.len(), curves, "{tool:?}");
            assert_eq!(s.report.dof, dof, "{tool:?}");
            assert_eq!(s.report.redundant, 0, "{tool:?}");
            assert_eq!(profile_count(&s), 1, "{tool:?}");
            assert!(s.clicks.is_empty(), "{tool:?}");
            s.undo();
            assert!(s.is_empty(), "{tool:?} is one undo step");
        }
    }

    #[test]
    fn circle_through_three_points_and_centre_rectangle_are_where_they_should_be() {
        let (mut s, _, _) = session();
        draw(&mut s, Tool::Circle3, &[at(10.0, 0.0), at(0.0, 10.0), at(-10.0, 0.0)]);
        let CurveKind::Circle { center, radius } = s.geo.curves[0].kind else { panic!() };
        let c = s.geo.point(center).unwrap();
        assert!(length(c) < 1e-9 && (radius - 10.0).abs() < 1e-9);

        let (mut s, _, _) = session();
        draw(&mut s, Tool::CenterRectangle, &[ORIGIN_CLICK, at(30.0, 20.0)]);
        let xs: Vec<f64> = s.geo.points.iter().map(|p| p.at[0]).collect();
        assert!(xs.iter().any(|x| (x - 30.0).abs() < 1e-6) && xs.iter().any(|x| (x + 30.0).abs() < 1e-6));
        // Dimensioning one side keeps the rectangle centred on the origin.
        s.set_tool(Tool::Dimension);
        let top = s.geo.curves.iter().find(|c| !c.construction && s.line_ends(c.id).is_some_and(|(a, b)| a[1] > 0.0 && b[1] > 0.0)).unwrap().id;
        s.dimension_click(Some(Pick::Curve(top)), [0.0, 30.0]);
        s.dimension_click(None, [0.0, 30.0]);
        s.dim_edit.as_mut().unwrap().text = "100".into();
        s.apply_dim_edit();
        let (a, b) = s.line_ends(top).unwrap();
        assert!((a[0] + b[0]).abs() < 1e-6 && (a[0] - b[0]).abs() > 99.9, "{a:?} {b:?}");
    }

    #[test]
    fn arcs_close_an_outline() {
        let (mut s, _, _) = session();
        // A half disc: a three-point arc over a line.
        draw(&mut s, Tool::Arc3, &[at(-10.0, 0.0), at(10.0, 0.0), at(0.0, 10.0)]);
        let CurveKind::Arc { center, start, end } = s.geo.curves[0].kind else { panic!() };
        assert!(length(s.geo.point(center).unwrap()) < 1e-9);
        // Counter-clockwise through the top means it starts on the right.
        assert!(s.geo.point(start).unwrap()[0] > 0.0);
        let chord = [Anchor { id: Some(start), at: s.geo.point(start).unwrap(), on: Attach::None }, Anchor { id: Some(end), at: s.geo.point(end).unwrap(), on: Attach::None }];
        draw(&mut s, Tool::Line, &chord);
        assert_eq!(profile_count(&s), 1);

        // Centre, start, end: the short way round.
        let (mut s, _, _) = session();
        draw(&mut s, Tool::Arc, &[ORIGIN_CLICK, at(10.0, 0.0), at(0.0, 7.0)]);
        let outline = s.outline(&s.geo.curves[0].kind);
        assert!(outline.iter().all(|p| p[0] > -1e-9 && p[1] > -1e-9 && (length(*p) - 10.0).abs() < 1e-6), "a quarter turn in the first quadrant");

        // A tangent arc leaves the line without a corner.
        let (mut s, _, _) = session();
        draw(&mut s, Tool::Line, &[ORIGIN_CLICK, at(20.0, 0.0)]);
        s.set_tool(Tool::TangentArc);
        s.click_at(at(5.0, 5.0), None);
        assert!(s.message.take().is_some() && s.clicks.is_empty(), "it has to start on a line end");
        let end = s.geo.points[0].id;
        draw(&mut s, Tool::TangentArc, &[Anchor { id: Some(end), at: [20.0, 0.0], on: Attach::None }, at(30.0, 10.0)]);
        let CurveKind::Arc { center, .. } = s.geo.curves[1].kind else { panic!() };
        let c = s.geo.point(center).unwrap();
        assert!((c[0] - 20.0).abs() < 1e-6 && (c[1] - 10.0).abs() < 1e-6, "{c:?}");
        assert!(s.geo.constraints.iter().any(|k| matches!(k.kind, K::Tangent { .. })));
        assert_eq!((s.report.dof, s.report.redundant), (4, 0), "the line's end, and where the arc ends");
    }

    #[test]
    fn the_pointer_chooses_the_kind_of_dimension() {
        let (mut s, _, _) = session();
        draw(&mut s, Tool::Line, &[ORIGIN_CLICK, at(40.0, 30.0)]);
        let line = s.geo.curves[0].id;
        let kind = |s: &SketchSession, cursor| s.dim_kind(DimTarget::Line(line), cursor).unwrap();
        assert!(matches!(kind(&s, [20.0, 50.0]), K::HorizontalDistance { value, .. } if (value - 40.0).abs() < 1e-9));
        assert!(matches!(kind(&s, [60.0, 15.0]), K::VerticalDistance { value, .. } if (value - 30.0).abs() < 1e-9));
        assert!(matches!(kind(&s, [50.0, 45.0]), K::Distance { value, .. } if (value - 50.0).abs() < 1e-9));

        // Place it, and the value stays where it was put.
        s.set_tool(Tool::Dimension);
        s.dimension_click(Some(Pick::Curve(line)), [20.0, 50.0]);
        assert!(s.dim_edit.is_none(), "the first click only picks");
        s.dimension_click(None, [20.0, 50.0]);
        s.dim_edit.as_mut().expect("the value box opens").text = "30*2".into();
        s.apply_dim_edit();
        let c = s.geo.constraints.last().unwrap().clone();
        assert!(matches!(c.kind, K::HorizontalDistance { value, .. } if value == 60.0));
        let layout = s.dimension_layout(&c.kind, c.label, 5.0).unwrap();
        assert!((layout.label[1] - 50.0).abs() < 1e-9 && layout.arrows.len() == 2);
        assert!((s.geo.points[0].at[0] - 60.0).abs() < 1e-6);

        // Two lines give an angle; a point and a line give a distance.
        draw(&mut s, Tool::Line, &[ORIGIN_CLICK, at(50.0, -10.0)]);
        let second = s.geo.curves[1].id;
        s.set_tool(Tool::Dimension);
        s.dimension_click(Some(Pick::Curve(line)), [0.0, 0.0]);
        s.dimension_click(Some(Pick::Curve(second)), [0.0, 0.0]);
        assert_eq!(s.dim_target, Some(DimTarget::Lines(line, second)));
        s.dimension_click(None, [30.0, 5.0]);
        assert!(matches!(s.geo.constraints.last().unwrap().kind, K::Angle { .. }));
        s.apply_dim_edit();
        let tip = s.geo.points[1].id;
        s.dimension_click(Some(Pick::Point(tip)), [0.0, 0.0]);
        s.dimension_click(Some(Pick::Curve(line)), [0.0, 0.0]);
        assert_eq!(s.dim_target, Some(DimTarget::PointLine(tip, line)));
    }

    #[test]
    fn relations_can_be_added_listed_and_removed() {
        let (mut s, camera, rect) = session();
        draw(&mut s, Tool::Rectangle, &[ORIGIN_CLICK, at(50.0, 30.0)]);
        assert_eq!((s.geo.curves.len(), s.geo.constraints.len()), (4, 4));
        draw(&mut s, Tool::Circle, &[at(20.0, 15.0), at(26.0, 15.0)]);
        let circle = s.geo.curves.last().unwrap().id;

        // Dimension the bottom line to 60: click it, click to place, type the value.
        s.set_tool(Tool::Dimension);
        let hit = s.hit_test(screen(&s, &camera, rect, [25.0, 0.0]), &camera, rect);
        assert!(matches!(hit, Some(Pick::Curve(_))), "{hit:?}");
        s.dimension_click(hit, [25.0, -10.0]);
        s.dimension_click(None, [25.0, -10.0]);
        s.dim_edit.as_mut().expect("the value box opens").text = "60".into();
        s.apply_dim_edit();
        let corner = s.geo.points.iter().map(|p| p.at[0]).fold(0.0, f64::max);
        assert!((corner - 60.0).abs() < 1e-6);
        assert_eq!(s.report.dof, 4, "height, plus the circle's position and size");

        // A second dimension on the same line is refused and leaves no trace.
        s.dimension_click(hit, [25.0, -10.0]);
        s.dimension_click(None, [25.0, -10.0]);
        assert!(s.message.take().is_some());
        assert_eq!(s.geo.constraints.iter().filter(|c| c.kind.value().is_some()).count(), 1);

        // Relations follow the selection: one line + one circle allows only Tangent.
        s.set_tool(Tool::Select);
        s.selection = vec![hit.unwrap(), Pick::Curve(circle)];
        assert!(s.can_relate(Relation::Tangent) && !s.can_relate(Relation::Parallel) && !s.can_relate(Relation::Horizontal));
        s.relate(Relation::Tangent);
        let tangent = s.geo.constraints.last().unwrap().id;
        let center = match s.geo.curve(circle).unwrap().kind {
            CurveKind::Circle { center, .. } => s.geo.point(center).unwrap(),
            _ => unreachable!(),
        };
        assert!((center[1] - s.geo.radius(circle).unwrap()).abs() < 1e-6, "the circle now rests on the bottom line");

        // Changing a value from the side panel is one undo step, and bad values are refused.
        let dimension = s.geo.constraints.iter().find(|c| c.kind.value().is_some()).unwrap().id;
        let steps = s.undo.len();
        s.panel_set_value(dimension, 70.0);
        s.panel_set_value(dimension, 80.0);
        s.flush_panel_edit();
        assert_eq!(s.undo.len(), steps + 1);
        assert!((s.geo.points.iter().map(|p| p.at[0]).fold(0.0, f64::max) - 80.0).abs() < 1e-6);
        s.undo();
        assert!((s.geo.points.iter().map(|p| p.at[0]).fold(0.0, f64::max) - 60.0).abs() < 1e-6);
        s.redo();

        // Removing the relation frees the circle again.
        let dof = s.report.dof;
        s.delete_constraint(tangent);
        assert_eq!(s.report.dof, dof + 1);

        // Deleting the circle removes its centre point and anything tied to it.
        s.selection = vec![Pick::Curve(circle)];
        s.delete_selection();
        assert_eq!(s.geo.curves.len(), 4);
        assert_eq!(s.geo.points.len(), 3);
    }

    #[test]
    fn fillet_rounds_a_corner_and_keeps_the_outline_closed() {
        let (mut s, _, _) = session();
        draw(&mut s, Tool::Rectangle, &[ORIGIN_CLICK, at(50.0, 30.0)]);
        let corner = s.geo.points.iter().find(|p| p.at == [50.0, 30.0]).unwrap().id;
        s.fillet_radius = 8.0;
        s.fillet_corner(corner);
        assert!(s.message.is_none(), "{:?}", s.message);
        assert_eq!(s.geo.curves.len(), 5);
        let arc = s.geo.curves.last().unwrap().id;
        assert!((s.geo.radius(arc).unwrap() - 8.0).abs() < 1e-6);
        let CurveKind::Arc { center, .. } = s.geo.curves.last().unwrap().kind else { panic!() };
        let c = s.geo.point(center).unwrap();
        assert!((c[0] - 42.0).abs() < 1e-6 && (c[1] - 22.0).abs() < 1e-6, "{c:?}");
        assert_eq!(profile_count(&s), 1);
        assert_eq!((s.report.dof, s.report.redundant), (2, 0), "still just width and height");
        // Stretching the rectangle keeps the arc tangent and its radius.
        let far = s.geo.points.iter().find(|p| (p.at[0] - 50.0).abs() < 1e-6 && p.at[1].abs() < 1e-6).unwrap().id;
        s.report = sketch::solve(&mut s.geo, Some((far, [70.0, 0.0])));
        let c = s.geo.point(center).unwrap();
        assert!((s.geo.radius(arc).unwrap() - 8.0).abs() < 1e-6 && (c[0] - 62.0).abs() < 0.2, "{c:?}");

        // Too big a radius, or a point that is not a corner, is refused with a reason.
        s.fillet_radius = 500.0;
        let other = s.geo.points.iter().find(|p| p.at[0].abs() < 0.5 && (p.at[1] - 30.0).abs() < 0.5).unwrap().id;
        s.fillet_corner(other);
        assert!(s.message.take().unwrap().contains("too large"));
        s.fillet_corner(center);
        assert!(s.message.take().is_some());
        assert_eq!(s.geo.curves.len(), 5);
    }

    #[test]
    fn mirror_makes_copies_that_follow_the_original() {
        let (mut s, _, _) = session();
        s.set_tool(Tool::Centerline);
        s.click_at(ORIGIN_CLICK, None);
        s.click_at(at(0.0, 40.0), Some(Relation::Vertical));
        let axis = s.geo.curves[0].id;
        draw(&mut s, Tool::Circle, &[at(15.0, 10.0), at(19.0, 10.0)]);
        draw(&mut s, Tool::Arc3, &[at(10.0, 25.0), at(20.0, 25.0), at(15.0, 30.0)]);
        let (circle, arc) = (s.geo.curves[1].id, s.geo.curves[2].id);
        s.set_tool(Tool::Select);
        s.selection = vec![Pick::Curve(circle)];
        assert!(!s.can_mirror(), "nothing to mirror across yet");
        s.selection = vec![Pick::Curve(axis), Pick::Curve(circle), Pick::Curve(arc)];
        assert!(s.can_mirror());
        let dof = s.report.dof;
        s.mirror_selection();
        assert!(s.message.is_none(), "{:?}", s.message);
        assert_eq!(s.geo.curves.len(), 5);
        assert_eq!(s.report.dof, dof, "the copies add no freedom of their own");
        let CurveKind::Circle { center: twin, .. } = s.geo.curves[3].kind else { panic!() };
        assert_eq!(s.geo.point(twin).unwrap(), [-15.0, 10.0]);
        // The mirrored arc bulges the same way up.
        let top = s.outline(&s.geo.curves[4].kind).iter().map(|p| p[1]).fold(f64::MIN, f64::max);
        assert!((top - 30.0).abs() < 1e-6, "{top}");
        // Move the original circle; its twin follows, and resizing one resizes both.
        let CurveKind::Circle { center, .. } = s.geo.curves[1].kind else { panic!() };
        s.report = sketch::solve(&mut s.geo, Some((center, [22.0, 14.0])));
        let (p, q) = (s.geo.point(center).unwrap(), s.geo.point(twin).unwrap());
        assert!((p[0] + q[0]).abs() < 1e-6 && (p[1] - q[1]).abs() < 1e-6 && (p[0] - 22.0).abs() < 0.2, "{p:?} {q:?}");
        s.set_tool(Tool::Dimension);
        s.dimension_click(Some(Pick::Curve(circle)), [30.0, 30.0]);
        s.dimension_click(None, [30.0, 30.0]);
        s.dim_edit.as_mut().unwrap().text = "12".into();
        s.apply_dim_edit();
        assert!((s.geo.radius(s.geo.curves[3].id).unwrap() - 6.0).abs() < 1e-6);
        s.undo();
        s.undo();
        assert_eq!(s.geo.curves.len(), 3, "the mirror is one undo step");
    }

    #[test]
    fn patterns_copy_the_selection() {
        let (mut s, _, _) = session();
        draw(&mut s, Tool::Rectangle, &[at(10.0, 0.0), at(20.0, 6.0)]);
        s.set_tool(Tool::Select);
        s.selection = s.geo.curves.iter().map(|c| Pick::Curve(c.id)).collect();
        s.start_pattern(PatternKind::Linear);
        let p = s.pattern.as_mut().unwrap();
        assert_eq!((p.count, p.spacing), (3, 15.0));
        p.count = 4;
        p.spacing = 25.0;
        p.angle = 90.0;
        s.apply_pattern();
        assert!(s.message.is_none() && s.pattern.is_none());
        assert_eq!(s.geo.curves.len(), 16);
        assert_eq!(profile_count(&s), 4);
        let top = s.geo.points.iter().map(|p| p.at[1]).fold(f64::MIN, f64::max);
        assert!((top - 81.0).abs() < 1e-6, "{top}");
        // Copies keep the size of the original: widen it and they widen too.
        s.set_tool(Tool::Dimension);
        let bottom = s.geo.curves[0].id;
        s.dimension_click(Some(Pick::Curve(bottom)), [15.0, -5.0]);
        s.dimension_click(None, [15.0, -5.0]);
        s.dim_edit.as_mut().unwrap().text = "14".into();
        s.apply_dim_edit();
        let last = s.geo.curves[12].id;
        let (a, b) = s.line_ends(last).unwrap();
        assert!((length(sub(a, b)) - 14.0).abs() < 1e-6);
        s.undo();
        s.undo();
        assert_eq!(s.geo.curves.len(), 4, "the pattern is one undo step");

        // Circular: six holes around the origin.
        let (mut s, _, _) = session();
        draw(&mut s, Tool::Circle, &[at(20.0, 0.0), at(23.0, 0.0)]);
        s.set_tool(Tool::Select);
        s.selection = vec![Pick::Curve(s.geo.curves[0].id)];
        s.start_pattern(PatternKind::Circular);
        s.apply_pattern();
        assert_eq!(s.geo.curves.len(), 6);
        let centres: Vec<V2> = s.geo.curves.iter().map(|c| s.geo.point(curve_points(&c.kind)[0]).unwrap()).collect();
        assert!(centres.iter().all(|c| (length(*c) - 20.0).abs() < 1e-6));
        assert!((centres[3][0] + 20.0).abs() < 1e-6 && centres[3][1].abs() < 1e-6, "the fourth sits opposite the first");
        assert_eq!(profile_count(&s), 6);
        // A part turn puts a copy at each end.
        s.selection = vec![Pick::Curve(s.geo.curves[0].id)];
        s.start_pattern(PatternKind::Circular);
        let p = s.pattern.as_mut().unwrap();
        p.count = 3;
        p.total = 90.0;
        assert!(s.escape() && s.pattern.is_none(), "Esc backs out without adding anything");
        assert_eq!(s.geo.curves.len(), 6);
    }

    #[test]
    fn the_face_demo_builds() {
        let (mut s, _, _) = session();
        s.demo_face_sketch();
        assert!(s.message.is_none(), "{:?}", s.message);
        assert_eq!(sketch::profiles(&s.finished_geometry()).unwrap().len(), 1, "a plate with two mirrored holes");
        assert!(s.geo.constraints.iter().any(|c| matches!(c.kind, K::Symmetric { .. })));
    }

    #[test]
    fn chamfer_cuts_a_corner_and_can_be_resized() {
        let (mut s, _, _) = session();
        draw(&mut s, Tool::Rectangle, &[ORIGIN_CLICK, at(50.0, 30.0)]);
        let corner = s.geo.points.iter().find(|p| p.at == [50.0, 30.0]).unwrap().id;
        s.chamfer_distance = 5.0;
        s.chamfer_corner(corner);
        assert!(s.message.is_none(), "{:?}", s.message);
        assert_eq!(s.geo.curves.len(), 5);
        assert_eq!((s.report.dof, s.report.redundant), (2, 0), "still just width and height");
        assert_eq!(profile_count(&s), 1);
        let (a, b) = s.line_ends(s.geo.curves[4].id).unwrap();
        let mut ends = [a, b];
        ends.sort_by(|p, q| p[0].total_cmp(&q[0]));
        assert!(length(sub(ends[0], [45.0, 30.0])) < 1e-6 && length(sub(ends[1], [50.0, 25.0])) < 1e-6, "{ends:?}");
        // Its two distances are ordinary dimensions: change one and that side moves.
        let dimension = s.geo.constraints.iter().find(|c| c.kind.value().is_some()).unwrap().id;
        s.panel_set_value(dimension, 12.0);
        s.flush_panel_edit();
        let lengths: Vec<f64> = s.geo.constraints.iter().filter_map(|c| c.kind.value()).collect();
        assert_eq!(lengths, vec![12.0, 5.0]);
        assert_eq!(profile_count(&s), 1);
        s.chamfer_distance = 400.0;
        s.chamfer_corner(s.geo.points[0].id);
        assert!(s.message.take().unwrap().contains("too large"));
    }

    #[test]
    fn clicks_catch_midpoints_curves_and_points() {
        let (mut s, camera, rect) = session();
        draw(&mut s, Tool::Line, &[ORIGIN_CLICK, at(40.0, 0.0)]);
        draw(&mut s, Tool::Circle, &[at(60.0, 20.0), at(70.0, 20.0)]);
        let (base, circle) = (s.geo.curves[0].id, s.geo.curves[1].id);
        s.set_tool(Tool::Line);
        let catch = |s: &SketchSession, p: V2| s.snap(screen(s, &camera, rect, p), &camera, rect).unwrap().here;
        // Near the middle of the line: exactly the middle. Elsewhere on it: on the line. Near its end: the end point.
        let mid = catch(&s, [20.3, 0.4]);
        assert_eq!((mid.at, mid.on, mid.id), ([20.0, 0.0], Attach::Midpoint(base), None));
        let on = catch(&s, [31.0, 0.5]);
        assert!(on.on == Attach::Line(base) && on.at[1].abs() < 1e-9 && (on.at[0] - 31.0).abs() < 1e-3, "{on:?}");
        assert_eq!(catch(&s, [39.7, -0.4]).id, Some(s.geo.points[0].id));
        let rim = catch(&s, [67.2, 27.2]);
        assert!(rim.on == Attach::Circle(circle) && (length(sub(rim.at, [60.0, 20.0])) - 10.0).abs() < 1e-6 && (rim.at[0] - rim.at[1] - 40.0).abs() < 1e-3, "{rim:?}");
        // Near the top, right, left or bottom of the circle: exactly that point.
        for (k, near, exact) in [(0u8, [70.3, 20.4], [70.0, 20.0]), (1, [60.3, 30.4], [60.0, 30.0]), (2, [49.7, 19.6], [50.0, 20.0]), (3, [59.6, 10.3], [60.0, 10.0])] {
            let q = catch(&s, near);
            assert_eq!((q.at, q.on), (exact, Attach::Quadrant(circle, k)));
        }
        assert_eq!(catch(&s, [10.0, 25.0]).on, Attach::None);
        // Free space level with a point lines up with it, and says which point.
        let lined = s.snap(screen(&s, &camera, rect, [25.0, 20.4]), &camera, rect).unwrap();
        assert_eq!((lined.here.at[1], lined.aligned[1]), (20.0, Some([60.0, 20.0])));

        // A line from the midpoint to the circle keeps both ends attached.
        for p in [[20.3, 0.4], [67.2, 27.2]] {
            let pos = screen(&s, &camera, rect, p);
            s.place(pos, &camera, rect);
        }
        s.escape();
        // And one from the top of the circle stays at the top when the circle moves.
        for p in [[60.3, 30.4], [90.0, 45.0]] {
            let pos = screen(&s, &camera, rect, p);
            s.place(pos, &camera, rect);
        }
        s.escape();
        let CurveKind::Circle { center, .. } = s.geo.curves[1].kind else { panic!() };
        s.report = sketch::solve(&mut s.geo, Some((center, [64.0, 26.0])));
        let (top, c, r) = (s.line_ends(s.geo.curves[3].id).unwrap().0, s.geo.point(center).unwrap(), s.geo.radius(circle).unwrap());
        assert!((top[0] - c[0]).abs() < 1e-5 && (top[1] - c[1] - r).abs() < 1e-5, "{top:?} {c:?} {r}");
        assert!(s.geo.constraints.iter().any(|c| matches!(c.kind, K::Midpoint { line, .. } if line == base)));
        assert!(s.geo.constraints.iter().any(|c| matches!(c.kind, K::PointOnCircle { circle: c2, .. } if c2 == circle)));
        // Stretch the base line: the new line's start stays in its middle.
        let end = s.geo.points[0].id;
        s.report = sketch::solve(&mut s.geo, Some((end, [80.0, 0.0])));
        let (a, _) = s.line_ends(s.geo.curves[2].id).unwrap();
        let tip = s.geo.point(end).unwrap();
        assert!((a[0] - tip[0] / 2.0).abs() < 1e-6 && (a[1] - tip[1] / 2.0).abs() < 1e-6, "{a:?} {tip:?}");
    }

    #[test]
    fn a_point_dropped_on_another_merges_with_it() {
        let (mut s, _, _) = session();
        draw(&mut s, Tool::Line, &[ORIGIN_CLICK, at(40.0, 0.0)]);
        s.escape();
        draw(&mut s, Tool::Line, &[at(41.0, 3.0), at(40.0, 30.0)]);
        s.escape();
        draw(&mut s, Tool::Line, &[at(1.0, 31.0), at(-2.0, 2.0)]);
        s.escape();
        assert_eq!(s.geo.points.len(), 5);
        assert!(sketch::profiles(&s.finished_geometry()).is_err(), "three loose lines are not an outline");
        let ids: Vec<Id> = s.geo.points.iter().map(|p| p.id).collect();
        // Close the outline by dropping ends onto ends.
        s.attach_point(ids[1], Anchor { id: Some(ids[0]), at: [40.0, 0.0], on: Attach::None });
        s.attach_point(ids[3], Anchor { id: Some(ids[2]), at: [40.0, 30.0], on: Attach::None });
        s.attach_point(ids[4], Anchor { id: Some(ORIGIN), at: [0.0, 0.0], on: Attach::None });
        assert_eq!(s.geo.points.len(), 2);
        assert_eq!(s.geo.curves.len(), 3);
        assert_eq!(profile_count(&s), 1);
        s.undo();
        assert_eq!(s.geo.points.len(), 3, "each merge is one undo step");
        // Dropping a point on a line ties it there.
        let (mut s, _, _) = session();
        draw(&mut s, Tool::Line, &[ORIGIN_CLICK, at(40.0, 0.0)]);
        s.escape();
        draw(&mut s, Tool::Line, &[at(10.0, 20.0), at(20.0, 1.0)]);
        s.escape();
        let (base, tip) = (s.geo.curves[0].id, s.geo.points[2].id);
        s.attach_point(tip, Anchor { id: None, at: [20.0, 0.0], on: Attach::Midpoint(base) });
        let ((a, b), tip) = (s.line_ends(base).unwrap(), s.geo.point(tip).unwrap());
        assert!(length(sub(tip, mul(add(a, b), 0.5))) < 1e-6, "{tip:?} is the middle of {a:?} to {b:?}");
    }

    #[test]
    fn trim_cuts_back_to_crossings() {
        // A line through a circle: trimming the part inside leaves two stubs that stay on the circle.
        let (mut s, _, _) = session();
        draw(&mut s, Tool::Circle, &[ORIGIN_CLICK, at(10.0, 0.0)]);
        draw(&mut s, Tool::Line, &[at(-20.0, 0.0), at(20.0, 0.0)]);
        s.escape();
        let (circle, line) = (s.geo.curves[0].id, s.geo.curves[1].id);
        s.trim_at(line, [1.0, 0.0]);
        assert!(s.message.is_none(), "{:?}", s.message);
        assert_eq!(s.geo.curves.len(), 3);
        let mut inner: Vec<f64> = [s.geo.curves[1].id, s.geo.curves[2].id].iter().flat_map(|id| { let (a, b) = s.line_ends(*id).unwrap(); [a[0], b[0]] }).collect();
        inner.sort_by(f64::total_cmp);
        assert!((inner[1] + 10.0).abs() < 1e-6 && (inner[2] - 10.0).abs() < 1e-6, "{inner:?}");
        assert_eq!(s.geo.constraints.iter().filter(|c| matches!(c.kind, K::PointOnCircle { circle: c2, .. } if c2 == circle)).count(), 2);
        s.undo();
        assert_eq!(s.geo.curves.len(), 2, "one undo step");

        // Trimming the outer end instead shortens the line; trimming the circle between the crossings leaves half of it.
        s.trim_at(line, [15.0, 0.0]);
        let (a, b) = s.line_ends(line).unwrap();
        assert!((a[0] + 20.0).abs() < 1e-6 && (b[0] - 10.0).abs() < 1e-6, "{a:?} {b:?}");
        s.trim_at(circle, [0.0, -10.0]);
        assert!(matches!(s.geo.curve(circle).unwrap().kind, CurveKind::Arc { .. }));
        let outline = s.outline(&s.geo.curve(circle).unwrap().kind);
        assert!(outline.iter().all(|p| p[1] > -1e-6) && outline.iter().any(|p| p[1] > 9.9), "the upper half is kept");
        // Something that crosses nothing goes entirely.
        let count = s.geo.curves.len();
        draw(&mut s, Tool::Line, &[at(40.0, 40.0), at(50.0, 45.0)]);
        s.escape();
        let lone = s.geo.curves.last().unwrap().id;
        s.trim_at(lone, [45.0, 42.5]);
        assert_eq!(s.geo.curves.len(), count);

        // Two crossed rectangles trimmed into an L: still one closed outline.
        let (mut s, _, _) = session();
        draw(&mut s, Tool::Rectangle, &[ORIGIN_CLICK, at(40.0, 10.0)]);
        draw(&mut s, Tool::Rectangle, &[at(30.0, -5.0), at(50.0, 30.0)]);
        for (pick, click) in [([40.0, 5.0], [40.0, 5.0]), ([30.0, 5.0], [30.0, 5.0]), ([35.0, 0.0], [35.0, 0.0]), ([35.0, 10.0], [35.0, 10.0]), ([30.0, -2.0], [30.0, -2.0])] {
            let id = s.geo.curves.iter().find(|c| s.outline(&c.kind).windows(2).any(|w| { let d = sub(w[1], w[0]); let t = (dot(sub(pick, w[0]), d) / dot(d, d)).clamp(0.0, 1.0); length(sub(pick, add(w[0], mul(d, t)))) < 1e-6 })).map(|c| c.id);
            if let Some(id) = id {
                s.trim_at(id, click);
            }
        }
        assert!(s.message.is_none(), "{:?}", s.message);
    }

    #[test]
    fn a_box_selects_what_is_inside_it() {
        let (mut s, camera, rect) = session();
        draw(&mut s, Tool::Circle, &[at(10.0, 10.0), at(13.0, 10.0)]);
        draw(&mut s, Tool::Line, &[at(-30.0, -20.0), at(30.0, -20.0)]);
        s.escape();
        let corner = |s: &SketchSession, p: V2| screen(s, &camera, rect, p);
        // Left to right around the circle only.
        s.select_in_box(corner(&s, [0.0, 20.0]), corner(&s, [20.0, 0.0]), false, &camera, rect);
        assert_eq!(s.selection.iter().filter(|p| matches!(p, Pick::Curve(_))).count(), 1);
        // Left to right over part of the line takes nothing new; right to left takes it.
        s.select_in_box(corner(&s, [-10.0, -10.0]), corner(&s, [5.0, -30.0]), false, &camera, rect);
        assert!(s.selection.is_empty());
        s.select_in_box(corner(&s, [5.0, -10.0]), corner(&s, [-10.0, -30.0]), false, &camera, rect);
        assert_eq!(s.selection, vec![Pick::Curve(s.geo.curves[1].id)]);
    }

    #[test]
    fn offset_copies_stay_a_set_distance_away() {
        let (mut s, _, _) = session();
        draw(&mut s, Tool::Rectangle, &[ORIGIN_CLICK, at(40.0, 20.0)]);
        draw(&mut s, Tool::Circle, &[at(60.0, 10.0), at(65.0, 10.0)]);
        s.set_tool(Tool::Select);
        s.selection = s.geo.curves.iter().map(|c| Pick::Curve(c.id)).collect();
        s.start_pattern(PatternKind::Offset);
        s.pattern.as_mut().unwrap().spacing = -3.0; // to the right of a counter-clockwise outline: outward
        s.apply_pattern();
        assert!(s.message.is_none(), "{:?}", s.message);
        assert_eq!(s.geo.curves.len(), 10);
        assert_eq!(s.geo.points.len(), 3 + 1 + 4, "the moved rectangle has four corners, not eight");
        let xs: Vec<f64> = s.geo.points.iter().map(|p| p.at[0]).collect();
        assert!(xs.iter().any(|x| (x + 3.0).abs() < 1e-6) && xs.iter().any(|x| (x - 43.0).abs() < 1e-6), "{xs:?}");
        assert!((s.geo.radius(s.geo.curves[9].id).unwrap() - 2.0).abs() < 1e-9, "inward for the circle on that side");
        assert_eq!(profile_count(&s), 2, "the frame between the rectangles, and the ring");
        // Stretch the original: the copy keeps its distance.
        let corner = s.geo.points.iter().find(|p| p.at == [40.0, 20.0]).unwrap().id;
        s.report = sketch::solve(&mut s.geo, Some((corner, [50.0, 26.0])));
        let far = s.geo.points.iter().map(|p| p.at[0]).filter(|x| *x < 59.0).fold(f64::MIN, f64::max); // leaving out the circle's centre
        let edge = s.geo.point(corner).unwrap()[0];
        assert!((far - edge - 3.0).abs() < 1e-6, "{far} {edge}");
    }

    #[test]
    fn a_sketch_can_be_moved_off_its_plane() {
        let (mut s, _, _) = session();
        s.set_offset(25.0);
        assert_eq!(s.plane, Plane::Offset { plane: Box::new(Plane::Xy), distance: 25.0 });
        assert_eq!(s.frame.origin, [0.0, 0.0, 25.0]);
        s.set_offset(0.0);
        assert_eq!(s.plane, Plane::Xy);
        let again = SketchSession::new(None, Plane::Offset { plane: Box::new(Plane::Xz), distance: 4.0 }, SketchGeometry::default()).unwrap();
        assert_eq!(again.offset, 4.0);
    }

    #[test]
    fn splines_and_ellipses_can_be_drawn() {
        let (mut s, _, _) = session();
        // A leaf: a line closed by a spline through two points. Its end clicks reuse the line's ends.
        draw(&mut s, Tool::Line, &[ORIGIN_CLICK, at(40.0, 0.0)]);
        s.escape();
        let tip = s.geo.points[0].id;
        s.set_tool(Tool::Spline);
        for click in [Anchor { id: Some(tip), at: [40.0, 0.0], on: Attach::None }, at(28.0, 12.0), at(12.0, 12.0), ORIGIN_CLICK] {
            s.click_at(click, None);
        }
        assert_eq!(s.geo.curves.len(), 1, "nothing is added until the spline is finished");
        s.finish_spline(false);
        assert!(matches!(&s.geo.curves[1].kind, CurveKind::Spline { points } if points.len() == 4));
        assert_eq!(profile_count(&s), 1);
        let outline = s.outline(&s.geo.curves[1].kind);
        assert!(outline.iter().any(|p| length(sub(*p, [28.0, 12.0])) < 1e-9), "the drawn curve passes through its points");
        // Clicking the first point again closes a spline.
        draw(&mut s, Tool::Spline, &[at(60.0, 0.0), at(70.0, 8.0), at(80.0, 0.0), at(70.0, -8.0), at(60.0, 0.0)]);
        assert!(matches!(&s.geo.curves[2].kind, CurveKind::Spline { points } if points.len() == 5 && points[0] == points[4]));
        // An ellipse: centre, one axis end, then the width.
        draw(&mut s, Tool::Ellipse, &[at(0.0, 40.0), at(15.0, 40.0), at(3.0, 46.0)]);
        let CurveKind::Ellipse { minor, .. } = s.geo.curves[3].kind else { panic!() };
        assert_eq!(s.geo.point(minor).unwrap(), [0.0, 46.0]);
        assert_eq!(profile_count(&s), 3);
        // Dragging the end of the long axis turns the ellipse; the short axis stays square to it.
        let CurveKind::Ellipse { center, major, .. } = s.geo.curves[3].kind else { panic!() };
        s.report = sketch::solve(&mut s.geo, Some((major, [10.0, 50.0])));
        let (c, a, b) = (s.geo.point(center).unwrap(), s.geo.point(major).unwrap(), s.geo.point(minor).unwrap());
        assert!(dot(sub(a, c), sub(b, c)).abs() < 1e-4, "{c:?} {a:?} {b:?}");
        s.trim_at(s.geo.curves[1].id, [20.0, 12.0]);
        assert!(s.message.take().unwrap().contains("cannot be trimmed"));
    }

    #[test]
    fn construction_lines_do_not_block_a_fillet() {
        // A centre rectangle has construction diagonals ending at every corner.
        let (mut s, _, _) = session();
        draw(&mut s, Tool::CenterRectangle, &[ORIGIN_CLICK, at(30.0, 20.0)]);
        let corner = s.geo.points.iter().find(|p| p.at == [30.0, 20.0]).unwrap().id;
        let dof = s.report.dof;
        s.fillet_radius = 5.0;
        s.fillet_corner(corner);
        assert!(s.message.is_none(), "{:?}", s.message);
        assert_eq!(s.geo.curves.iter().filter(|c| matches!(c.kind, CurveKind::Arc { .. })).count(), 1);
        assert_eq!(profile_count(&s), 1);
        assert_eq!((s.report.dof, s.report.redundant), (dof, 0), "the rectangle is as defined as before");
        // The diagonal still runs to the sharp corner, which stays where the two sides would meet.
        assert!(s.geo.point(corner).is_some());
        let far = s.geo.points.iter().find(|p| p.at == [-30.0, -20.0]).unwrap().id;
        s.chamfer_distance = 4.0;
        s.chamfer_corner(far);
        assert!(s.message.is_none(), "{:?}", s.message);
        assert_eq!(profile_count(&s), 1);
        // Three real lines at one point is still refused.
        let busy = s.geo.points[1].clone();
        draw(&mut s, Tool::Line, &[Anchor { id: Some(busy.id), at: busy.at, on: Attach::None }, at(80.0, 80.0)]);
        s.escape();
        s.fillet_corner(busy.id);
        assert!(s.message.take().unwrap().contains("exactly two lines"));
    }

    #[test]
    fn clicks_catch_the_part() {
        let (mut s, camera, rect) = session();
        let p = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
        // A 60 x 40 plate lying behind the Front plane, with a round hole: its four front edges, one back edge, the hole.
        let mut edges = vec![vec![(p(0., 0., 0.), p(60., 0., 0.))], vec![(p(60., 0., 0.), p(60., 40., 0.))], vec![(p(60., 40., 0.), p(0., 40., 0.))], vec![(p(0., 40., 0.), p(0., 0., 0.))], vec![(p(0., 0., -12.), p(60., 0., -12.))]];
        let around: Vec<Vec3> = (0..=24).map(|k| (k as f32 / 24.0 * std::f32::consts::TAU).sin_cos()).map(|(sin, cos)| p(20.0 + 6.0 * cos, 20.0 + 6.0 * sin, 0.0)).collect();
        edges.push(around.windows(2).map(|w| (w[0], w[1])).collect());
        // An edge that runs straight away from the sketch plane flattens to nothing and is ignored.
        edges.push(vec![(p(60., 40., 0.), p(60., 40., -12.))]);
        s.set_part_edges(&edges);
        assert_eq!(s.part_marks.iter().filter(|m| m.1 == "Corner").count(), 4, "front and back corners coincide once flattened");
        assert_eq!(s.part_marks.iter().filter(|m| m.1 == "Edge midpoint").count(), 4);
        assert_eq!(s.part_marks.iter().filter(|m| m.1 == "Centre").count(), 1);
        assert_eq!(s.part_marks.iter().filter(|m| m.1 == "Quadrant").count(), 4);
        s.set_tool(Tool::Line);
        let top = s.snap(screen(&s, &camera, rect, [20.2, 26.3]), &camera, rect).unwrap().here;
        assert_eq!((top.on, top.at[0] as f32, top.at[1] as f32), (Attach::Part("Quadrant"), 20.0, 26.0));

        s.set_tool(Tool::Line);
        let catch = |s: &SketchSession, at: V2| s.snap(screen(s, &camera, rect, at), &camera, rect).unwrap().here;
        assert_eq!((catch(&s, [59.6, 40.3]).at, catch(&s, [59.6, 40.3]).on), ([60.0, 40.0], Attach::Part("Corner")));
        assert_eq!((catch(&s, [30.2, 39.7]).at, catch(&s, [30.2, 39.7]).on), ([30.0, 40.0], Attach::Part("Edge midpoint")));
        let centre = catch(&s, [20.3, 19.8]);
        assert!(centre.on == Attach::Part("Centre") && length(sub(centre.at, [20.0, 20.0])) < 1e-4, "{centre:?}");
        let on = catch(&s, [45.0, 0.4]);
        assert!(on.on == Attach::PartEdge && on.at[1].abs() < 1e-9, "{on:?}");
        assert_eq!(catch(&s, [45.0, 20.0]).on, Attach::None);

        // A circle drawn on the hole's centre stays there; a line from a corner to an edge is fixed at the corner only.
        s.set_tool(Tool::Circle);
        for at in [[20.3, 19.8], [23.0, 20.0]] {
            let pos = screen(&s, &camera, rect, at);
            s.place(pos, &camera, rect);
        }
        let CurveKind::Circle { center, .. } = s.geo.curves[0].kind else { panic!() };
        assert!(!s.report.free_points.contains(&center) && s.report.dof == 1, "only its radius is free: {:?}", s.report);
        s.set_tool(Tool::Line);
        for at in [[59.6, 40.3], [45.0, 0.4]] {
            let pos = screen(&s, &camera, rect, at);
            s.place(pos, &camera, rect);
        }
        s.escape();
        let (a, b) = s.line_ends(s.geo.curves[1].id).unwrap();
        assert_eq!(a, [60.0, 40.0]);
        assert!(b[1].abs() < 1e-9);
        assert_eq!(s.report.free_points.len(), 1, "the end on the edge can still slide");
    }

    #[test]
    fn the_demo_sketch_builds() {
        let (mut s, _, _) = session();
        s.demo_shapes();
        assert!(s.message.is_none(), "{:?}", s.message);
        assert_eq!(s.geo.constraints.iter().filter(|c| c.kind.value().is_some()).count(), 3);
        assert_eq!(sketch::profiles(&s.finished_geometry()).unwrap().len(), 1, "one plate with four holes");
        let json = serde_json::to_string(&s.finished_geometry()).unwrap();
        let back: SketchGeometry = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s.finished_geometry(), "label positions survive saving");
    }
}
