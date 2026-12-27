//! Drawings: a sheet of paper with views of parts and assemblies, dimensions,
//! notes and a title block, and whatever is drawn on it by hand.
//!
//! A drawing is a file of its own (`*.drawing.json`) that names the parts it
//! shows. Nothing here knows how a part is built: a view is made from the
//! part's mesh and edges ([`project`]), which works out what is seen, what is
//! hidden, and what a section cuts through. [`layout`] turns the whole
//! drawing into plain lines, arcs and text on the sheet, and that one list is
//! what the window draws and what is written out as PDF, DXF, SVG or PNG.

use crate::kernel::RenderMesh;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub type P2 = [f64; 2];
pub type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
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
        a
    } else {
        [a[0] / l, a[1] / l, a[2] / l]
    }
}
fn mix(a: V3, b: V3, t: f64) -> V3 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}
fn gap(a: P2, b: P2) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

// --- the file ------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Drawing {
    #[serde(default)]
    pub sheet: Sheet,
    #[serde(default)]
    pub title: Title,
    #[serde(default)]
    pub views: Vec<View>,
    #[serde(default)]
    pub dimensions: Vec<Dimension>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub balloons: Vec<Balloon>,
    /// Where the parts list stands on the sheet (its top right corner), when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts_list: Option<P2>,
    /// What is drawn straight onto the sheet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub draft: Vec<Entity>,
    /// What must stay true of what is drawn: this line level, these two parallel, this end on that one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<Relation>,
}

/// A point of something drawn on the sheet: an end of a line or an arc, or the middle of a circle or an arc.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Spot {
    A,
    B,
    Centre,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct At {
    /// Which drawn thing, by its place in `draft`.
    pub entity: usize,
    pub spot: Spot,
}

/// Something that stays true of what is drawn on the sheet while it is moved and changed. `line`, `circle`, `a`
/// and `b` (where they are not points) are places in `draft`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Relation {
    Horizontal { line: usize },
    Vertical { line: usize },
    Parallel { a: usize, b: usize },
    Perpendicular { a: usize, b: usize },
    EqualLength { a: usize, b: usize },
    EqualRadius { a: usize, b: usize },
    Coincident { a: At, b: At },
    PointOnLine { point: At, line: usize },
    PointOnCircle { point: At, circle: usize },
    Midpoint { point: At, line: usize },
    Tangent { line: usize, circle: usize },
    Fixed { point: At },
    /// The line keeps this length.
    Length { line: usize, value: f64 },
    /// The circle or arc keeps this diameter.
    Diameter { circle: usize, value: f64 },
}

impl Relation {
    /// The drawn things it is about.
    pub fn entities(&self) -> Vec<usize> {
        use Relation::*;
        match *self {
            Horizontal { line } | Vertical { line } | Length { line, .. } => vec![line],
            Diameter { circle, .. } => vec![circle],
            Parallel { a, b } | Perpendicular { a, b } | EqualLength { a, b } | EqualRadius { a, b } => vec![a, b],
            Coincident { a, b } => vec![a.entity, b.entity],
            PointOnLine { point, line } | Midpoint { point, line } => vec![point.entity, line],
            PointOnCircle { point, circle } => vec![point.entity, circle],
            Tangent { line, circle } => vec![line, circle],
            Fixed { point } => vec![point.entity],
        }
    }

    /// The same relation with the drawn things renumbered.
    fn renumbered(mut self, to: &dyn Fn(usize) -> usize) -> Relation {
        use Relation::*;
        match &mut self {
            Horizontal { line } | Vertical { line } | Length { line, .. } => *line = to(*line),
            Diameter { circle, .. } => *circle = to(*circle),
            Parallel { a, b } | Perpendicular { a, b } | EqualLength { a, b } | EqualRadius { a, b } => (*a, *b) = (to(*a), to(*b)),
            Coincident { a, b } => (a.entity, b.entity) = (to(a.entity), to(b.entity)),
            PointOnLine { point, line } | Midpoint { point, line } => (point.entity, *line) = (to(point.entity), to(*line)),
            PointOnCircle { point, circle } => (point.entity, *circle) = (to(point.entity), to(*circle)),
            Tangent { line, circle } => (*line, *circle) = (to(*line), to(*circle)),
            Fixed { point } => point.entity = to(point.entity),
        }
        self
    }

    /// A few words for it.
    pub fn name(&self) -> &'static str {
        use Relation::*;
        match self {
            Horizontal { .. } => "level",
            Vertical { .. } => "upright",
            Parallel { .. } => "parallel",
            Perpendicular { .. } => "square",
            EqualLength { .. } | EqualRadius { .. } => "equal",
            Coincident { .. } => "joined",
            PointOnLine { .. } | PointOnCircle { .. } => "on",
            Midpoint { .. } => "middle",
            Tangent { .. } => "tangent",
            Fixed { .. } => "fixed",
            Length { .. } => "length kept",
            Diameter { .. } => "size kept",
        }
    }
}

impl Drawing {
    /// The drawn thing at `index` was replaced by `count` things (none, when it was deleted): relations and
    /// dimensions that were about it let go, and those about later things are renumbered.
    pub fn draft_replaced(&mut self, index: usize, count: usize) {
        let to = |e: usize| if e > index { e + count - 1 } else { e };
        self.relations.retain(|r| !r.entities().contains(&index));
        for r in &mut self.relations {
            *r = r.renumbered(&to);
        }
        for d in &mut self.dimensions {
            for hold in &mut d.hold {
                match hold {
                    Some(Hold::Drawn { entity, .. }) if *entity == index => *hold = None,
                    Some(Hold::Drawn { entity, .. }) => *entity = to(*entity),
                    _ => {}
                }
            }
        }
    }

    /// Where a point of a drawn thing is.
    pub fn spot(&self, at: At) -> Option<P2> {
        spot_of(self.draft.get(at.entity)?, at.spot)
    }

    /// Make what is drawn agree with its relations, moving it as little as possible. `drag` asks for one point to
    /// be somewhere. Nothing is changed when the relations contradict each other.
    pub fn settle(&mut self, drag: Option<(At, P2)>) -> Result<(), String> {
        use crate::sketch::{solve, Constraint, ConstraintKind as C, Curve, CurveKind, Point, SketchGeometry, Status};
        if self.relations.is_empty() {
            if let Some((at, to)) = drag {
                if let Some(e) = self.draft.get_mut(at.entity) {
                    move_spot(e, at.spot, to);
                }
            }
            return Ok(());
        }
        // Every drawn thing as points and a curve of the solver's.
        let point = |entity: usize, spot: Spot| (entity * 3 + 1 + spot as usize) as u32;
        let curve = |entity: usize| entity as u32 + 1;
        let mut g = SketchGeometry::default();
        for (i, e) in self.draft.iter().enumerate() {
            let mut add = |spot: Spot| {
                if let Some(at) = spot_of(e, spot) {
                    g.points.push(Point { id: point(i, spot), at });
                }
            };
            let kind = match e {
                Entity::Line { .. } => {
                    add(Spot::A);
                    add(Spot::B);
                    CurveKind::Line { a: point(i, Spot::A), b: point(i, Spot::B) }
                }
                Entity::Circle { radius, .. } => {
                    add(Spot::Centre);
                    CurveKind::Circle { center: point(i, Spot::Centre), radius: *radius }
                }
                Entity::Arc { .. } => {
                    add(Spot::A);
                    add(Spot::B);
                    add(Spot::Centre);
                    CurveKind::Arc { center: point(i, Spot::Centre), start: point(i, Spot::A), end: point(i, Spot::B) }
                }
                Entity::Text { .. } => continue,
            };
            g.curves.push(Curve { id: curve(i), construction: false, kind });
        }
        let is = |entity: usize, line: bool| matches!((self.draft.get(entity), line), (Some(Entity::Line { .. }), true) | (Some(Entity::Circle { .. } | Entity::Arc { .. }), false));
        let has = |at: At| self.spot(at).is_some();
        for (n, r) in self.relations.iter().enumerate() {
            let p = |at: At| point(at.entity, at.spot);
            let kind = match *r {
                Relation::Horizontal { line } if is(line, true) => C::Horizontal { line: curve(line) },
                Relation::Vertical { line } if is(line, true) => C::Vertical { line: curve(line) },
                Relation::Parallel { a, b } if is(a, true) && is(b, true) => C::Parallel { a: curve(a), b: curve(b) },
                Relation::Perpendicular { a, b } if is(a, true) && is(b, true) => C::Perpendicular { a: curve(a), b: curve(b) },
                Relation::EqualLength { a, b } if is(a, true) && is(b, true) => C::EqualLength { a: curve(a), b: curve(b) },
                Relation::EqualRadius { a, b } if is(a, false) && is(b, false) => C::EqualRadius { a: curve(a), b: curve(b) },
                Relation::Coincident { a, b } if has(a) && has(b) => C::Coincident { a: p(a), b: p(b) },
                Relation::PointOnLine { point, line } if has(point) && is(line, true) => C::PointOnLine { point: p(point), line: curve(line) },
                Relation::PointOnCircle { point, circle } if has(point) && is(circle, false) => C::PointOnCircle { point: p(point), circle: curve(circle) },
                Relation::Midpoint { point, line } if has(point) && is(line, true) => C::Midpoint { point: p(point), line: curve(line) },
                Relation::Tangent { line, circle } if is(line, true) && is(circle, false) => C::Tangent { line: curve(line), circle: curve(circle) },
                Relation::Fixed { point } if has(point) => C::Fixed { point: p(point) },
                Relation::Length { line, value } if is(line, true) => C::Distance { a: point(line, Spot::A), b: point(line, Spot::B), value },
                Relation::Diameter { circle, value } if is(circle, false) => C::Diameter { circle: curve(circle), value },
                // A relation about something that is no longer the right kind of thing is passed over.
                _ => continue,
            };
            g.constraints.push(Constraint { id: n as u32 + 1, kind, label: None });
        }
        g.validate()?;
        let drag = drag.filter(|(at, _)| has(*at)).map(|(at, to)| (point(at.entity, at.spot), to));
        let report = solve(&mut g, drag);
        if report.status == Status::OverDefined {
            return Err("The relations on the sheet contradict each other.".to_string());
        }
        // The pull on a dragged point is a soft one, and leaves it a hair short. Where the point could go all the
        // way, it is put exactly there and the rest settled round it.
        if let Some((id, to)) = drag.filter(|(id, to)| g.point(*id).is_some_and(|p| gap(p, *to) < 1e-2)) {
            let mut exact = g.clone();
            if let Some(p) = exact.points.iter_mut().find(|p| p.id == id) {
                p.at = to;
            }
            exact.constraints.push(Constraint { id: u32::MAX, kind: C::Fixed { point: id }, label: None });
            if solve(&mut exact, None).status != Status::OverDefined {
                g = exact;
            }
        }
        // And back.
        for (i, e) in self.draft.iter_mut().enumerate() {
            let now = |spot: Spot| g.point(point(i, spot));
            match e {
                Entity::Line { a, b, .. } => {
                    if let (Some(pa), Some(pb)) = (now(Spot::A), now(Spot::B)) {
                        (*a, *b) = (pa, pb);
                    }
                }
                Entity::Circle { center, radius, .. } => {
                    if let (Some(c), Some(r)) = (now(Spot::Centre), g.radius(curve(i))) {
                        (*center, *radius) = (c, r);
                    }
                }
                Entity::Arc { center, radius, from, to, .. } => {
                    if let (Some(c), Some(pa), Some(pb)) = (now(Spot::Centre), now(Spot::A), now(Spot::B)) {
                        *center = c;
                        *radius = gap(c, pa);
                        *from = (pa[1] - c[1]).atan2(pa[0] - c[0]).to_degrees();
                        *to = (pb[1] - c[1]).atan2(pb[0] - c[0]).to_degrees();
                    }
                }
                Entity::Text { .. } => {}
            }
        }
        Ok(())
    }
}

/// Where a point of a drawn thing is.
pub fn spot_of(e: &Entity, spot: Spot) -> Option<P2> {
    let on = |center: &P2, radius: f64, degrees: f64| [center[0] + radius * degrees.to_radians().cos(), center[1] + radius * degrees.to_radians().sin()];
    match (e, spot) {
        (Entity::Line { a, .. }, Spot::A) => Some(*a),
        (Entity::Line { b, .. }, Spot::B) => Some(*b),
        (Entity::Circle { center, .. }, Spot::Centre) | (Entity::Arc { center, .. }, Spot::Centre) => Some(*center),
        (Entity::Arc { center, radius, from, .. }, Spot::A) => Some(on(center, *radius, *from)),
        (Entity::Arc { center, radius, to, .. }, Spot::B) => Some(on(center, *radius, *to)),
        _ => None,
    }
}

/// Put a point of a drawn thing somewhere, with nothing else to keep true.
fn move_spot(e: &mut Entity, spot: Spot, to: P2) {
    match (e, spot) {
        (Entity::Line { a, .. }, Spot::A) => *a = to,
        (Entity::Line { b, .. }, Spot::B) => *b = to,
        (Entity::Circle { center, .. }, Spot::Centre) | (Entity::Arc { center, .. }, Spot::Centre) => *center = to,
        (Entity::Arc { center, radius, from, .. }, Spot::A) => (*radius, *from) = (gap(*center, to), (to[1] - center[1]).atan2(to[0] - center[0]).to_degrees()),
        (Entity::Arc { center, radius, to: end, .. }, Spot::B) => (*radius, *end) = (gap(*center, to), (to[1] - center[1]).atan2(to[0] - center[0]).to_degrees()),
        _ => {}
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Sheet {
    /// `A4`, `A3`, `A2`, `A1`, `A0` or `Letter`.
    pub size: String,
    #[serde(default)]
    pub portrait: bool,
}

impl Default for Sheet {
    fn default() -> Self {
        Self { size: "A3".into(), portrait: false }
    }
}

impl Sheet {
    /// Width and height in millimetres.
    pub fn size_mm(&self) -> P2 {
        let (long, short) = match self.size.to_uppercase().as_str() {
            "A0" => (1189.0, 841.0),
            "A1" => (841.0, 594.0),
            "A2" => (594.0, 420.0),
            "A4" => (297.0, 210.0),
            "LETTER" => (279.4, 215.9),
            "TABLOID" => (431.8, 279.4),
            _ => (420.0, 297.0),
        };
        if self.portrait {
            [short, long]
        } else {
            [long, short]
        }
    }
}

/// What the title block says.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Title {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub number: String,
    #[serde(default)]
    pub drawn_by: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub material: String,
}

/// Which way a view looks at the model. Y is up.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    #[default]
    Front,
    Back,
    Top,
    Bottom,
    Right,
    Left,
    Iso,
    /// Any other direction: towards the viewer, and up on the paper, both in the model. Used by views projected
    /// from a view that is not the front, and by auxiliary views square to a slanted face.
    Custom { toward: V3, up: V3 },
}

impl Look {
    pub const ALL: [Look; 7] = [Look::Front, Look::Top, Look::Right, Look::Iso, Look::Left, Look::Bottom, Look::Back];

    pub fn name(self) -> &'static str {
        match self {
            Look::Front => "Front",
            Look::Back => "Back",
            Look::Top => "Top",
            Look::Bottom => "Bottom",
            Look::Right => "Right",
            Look::Left => "Left",
            Look::Iso => "Isometric",
            Look::Custom { .. } => "Auxiliary",
        }
    }

    /// Right and up on the paper, and the direction towards the viewer, in the model.
    pub fn basis(self) -> (V3, V3, V3) {
        match self {
            Look::Front => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
            Look::Back => ([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]),
            Look::Right => ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
            Look::Left => ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]),
            Look::Top => ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
            Look::Bottom => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]),
            Look::Iso => {
                let toward = unit([1.0, 1.0, 1.0]);
                let right = unit(cross([0.0, 1.0, 0.0], toward));
                (right, cross(toward, right), toward)
            }
            Look::Custom { toward, up } => {
                let toward = unit(toward);
                let right = unit(cross(up, toward));
                (right, cross(toward, right), toward)
            }
        }
    }

    /// The view from a given side with a given way up: one of the named ones where it is one.
    pub fn facing(toward: V3, up: V3) -> Look {
        let wanted = Look::Custom { toward, up }.basis();
        let same = |a: V3, b: V3| dot(sub(a, b), sub(a, b)) < 1e-12;
        Look::ALL.into_iter().find(|l| {
            let (r, u, t) = l.basis();
            same(r, wanted.0) && same(u, wanted.1) && same(t, wanted.2)
        }).unwrap_or(Look::Custom { toward: wanted.2, up: wanted.1 })
    }

    /// The view that sits beside this one on the sheet in direction `side` (a unit step right, left, up or down),
    /// lined up with it. In first-angle projection the view to the right shows the left side; in third-angle, the right.
    pub fn beside(self, side: P2, first_angle: bool) -> Look {
        let (right, up, _) = self.basis();
        let s = if first_angle { -1.0 } else { 1.0 };
        if side[0].abs() >= side[1].abs() {
            let from = right.map(|c| c * side[0].signum() * s);
            Look::facing(from, up)
        } else {
            let from = up.map(|c| c * side[1].signum() * s);
            // Its right stays this view's right.
            Look::facing(from, cross(from, right))
        }
    }

    /// Where a point of the model falls on the paper (before scale), and how near the viewer it is.
    pub fn flat(self, p: V3) -> (P2, f64) {
        let (right, up, toward) = self.basis();
        ([dot(p, right), dot(p, up)], dot(p, toward))
    }
}

fn one() -> f64 {
    1.0
}
fn yes() -> bool {
    true
}

/// One view of a part or an assembly.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct View {
    pub id: String,
    /// The part or assembly file, relative to the drawing's folder.
    pub source: String,
    #[serde(default)]
    pub look: Look,
    /// Where on the sheet the middle of the view is, in mm from the bottom left.
    pub at: P2,
    /// Paper size over real size: 0.5 is 1:2.
    #[serde(default = "one")]
    pub scale: f64,
    /// Hidden edges drawn dashed.
    #[serde(default = "yes")]
    pub hidden: bool,
    /// A section: everything nearer the viewer than this depth (along the way the view looks) is cut away,
    /// and what the cut passes through is hatched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<f64>,
    /// For an assembly: how far apart its parts are shown, 0 to 1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub exploded: f64,
    /// A detail: only what lies within a circle of the model is drawn, usually at a larger scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Detail>,
    /// A stretch of a long part left out, so the rest can be drawn larger.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broken: Option<Break>,
    /// The view turned on the sheet about its middle, in degrees anticlockwise.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub turn: f64,
}

/// The stretch a broken view leaves out, measured in the model along the paper's across or up direction.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Break {
    /// The stretch runs across the paper (a piece of the view's width is left out); otherwise up it.
    pub across: bool,
    pub from: f64,
    pub to: f64,
}

/// How wide the gap of a broken view is on the paper, in mm.
const BREAK_GAP: f64 = 4.0;

/// The circle of the model a detail view shows.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Detail {
    /// Its centre, a point of the model.
    pub at: V3,
    /// Its radius in the model's own mm.
    pub radius: f64,
}

impl View {
    /// The break, in order, if this view has one that takes anything out.
    fn gap(&self) -> Option<(usize, f64, f64, f64)> {
        let b = self.broken.filter(|b| (b.to - b.from).abs() > 1e-9 && self.detail.is_none())?;
        Some((if b.across { 0 } else { 1 }, b.from.min(b.to), b.from.max(b.to), BREAK_GAP / self.scale.max(1e-9)))
    }

    /// A point of the projection with the broken stretch closed up.
    fn squeeze(&self, q: P2) -> P2 {
        let mut q = q;
        if let Some((k, from, to, gap)) = self.gap() {
            q[k] = if q[k] <= from { q[k] } else if q[k] >= to { q[k] - (to - from) + gap } else { from + gap * (q[k] - from) / (to - from) };
        }
        q
    }

    /// The point of the projection that sits at the view's place on the sheet.
    pub fn middle(&self, projection: &Projection) -> P2 {
        match self.detail {
            Some(detail) => self.look.flat(detail.at).0,
            None => {
                let (low, high) = (self.squeeze(projection.low), self.squeeze(projection.high));
                [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0]
            }
        }
    }

    /// Where a point of the projection falls on the sheet.
    pub fn place(&self, projection: &Projection, q: P2) -> P2 {
        self.place_closed(projection, self.squeeze(q))
    }

    /// The same for a point given with the broken stretch already closed up.
    fn place_closed(&self, projection: &Projection, q: P2) -> P2 {
        let middle = self.middle(projection);
        let (x, y) = ((q[0] - middle[0]) * self.scale, (q[1] - middle[1]) * self.scale);
        let (sin, cos) = self.turn.to_radians().sin_cos();
        [self.at[0] + x * cos - y * sin, self.at[1] + x * sin + y * cos]
    }

    /// The point of the projection under a place on the sheet.
    pub fn unplace(&self, projection: &Projection, sheet: P2) -> P2 {
        let middle = self.middle(projection);
        let (x, y) = (sheet[0] - self.at[0], sheet[1] - self.at[1]);
        let (sin, cos) = self.turn.to_radians().sin_cos();
        let mut q = [middle[0] + (x * cos + y * sin) / self.scale, middle[1] + (-x * sin + y * cos) / self.scale];
        if let Some((k, from, to, gap)) = self.gap() {
            q[k] = if q[k] <= from { q[k] } else if q[k] >= from + gap { q[k] + (to - from) - gap } else { from + (to - from) * (q[k] - from) / gap };
        }
        q
    }

    /// The parts of a line that a broken view still shows.
    fn unbroken(&self, l: [P2; 2]) -> Vec<[P2; 2]> {
        let Some((k, from, to, _)) = self.gap() else { return vec![l] };
        let at = |v: f64| {
            let t = (v - l[0][k]) / (l[1][k] - l[0][k]);
            [l[0][0] + (l[1][0] - l[0][0]) * t, l[0][1] + (l[1][1] - l[0][1]) * t]
        };
        let (lo, hi) = if l[0][k] <= l[1][k] { (l[0], l[1]) } else { (l[1], l[0]) };
        let mut kept = vec![];
        if lo[k] < from {
            kept.push([lo, if hi[k] <= from { hi } else { at(from) }]);
        }
        if hi[k] > to {
            kept.push([if lo[k] >= to { lo } else { at(to) }, hi]);
        }
        if lo[k] >= from && hi[k] <= to && (lo[k] == from && hi[k] == from || lo[k] == to && hi[k] == to) {
            kept.push(l);
        }
        kept
    }
}

/// The part of a line inside a circle, if any.
fn within(l: [P2; 2], centre: P2, radius: f64) -> Option<[P2; 2]> {
    let (d, f) = ([l[1][0] - l[0][0], l[1][1] - l[0][1]], [l[0][0] - centre[0], l[0][1] - centre[1]]);
    let (a, b, c) = (d[0] * d[0] + d[1] * d[1], 2.0 * (f[0] * d[0] + f[1] * d[1]), f[0] * f[0] + f[1] * f[1] - radius * radius);
    if a < 1e-18 {
        return (c <= 0.0).then_some(l);
    }
    let disc = b * b - 4.0 * a * c;
    if disc <= 0.0 {
        return None;
    }
    let (t0, t1) = (((-b - disc.sqrt()) / (2.0 * a)).max(0.0), ((-b + disc.sqrt()) / (2.0 * a)).min(1.0));
    (t1 - t0 > 1e-9).then(|| [[l[0][0] + d[0] * t0, l[0][1] + d[1] * t0], [l[0][0] + d[0] * t1, l[0][1] + d[1] * t1]])
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DimKind {
    /// The distance across the paper.
    Horizontal,
    /// The distance up the paper.
    Vertical,
    /// The straight distance between the two points.
    #[default]
    Aligned,
    /// A circle's diameter: `a` is its centre, `b` a point on it.
    Diameter,
    /// An arc's radius: `a` is its centre, `b` a point on it.
    Radius,
    /// The angle at `a` between the directions to `b` and to `c`.
    Angle,
}

/// What a dimension's point holds on to, so that it follows when the part changes.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case", tag = "on")]
pub enum Hold {
    /// An end of an edge of the part. `along` is the way the edge leaves that end, to know the edge again by.
    End {
        edge: u32,
        last: bool,
        #[serde(default)]
        along: V3,
    },
    /// The middle of a round edge. `axis` is the way the circle faces.
    Centre {
        edge: u32,
        #[serde(default)]
        axis: V3,
    },
    /// A point on a round edge.
    Rim {
        edge: u32,
        #[serde(default)]
        axis: V3,
    },
    /// An end of the outline of a curved face, as one view sees it: the `nth` of the `of` ends that face shows,
    /// counted across the view and then up it.
    Outline { face: u32, nth: u32, of: u32 },
    /// A point of something drawn on the sheet.
    Drawn { entity: usize, spot: Spot },
}

/// How far a dimension can be trusted after the part changed.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Doubt {
    #[default]
    None,
    /// The part changed shape and this dimension followed an edge that looked the same. Worth a look.
    Check,
    /// What it measured is gone. It stays where it last was.
    Lost,
}

fn no_doubt(d: &Doubt) -> bool {
    *d == Doubt::None
}

fn edge_pieces(mesh: &RenderMesh) -> std::collections::BTreeMap<u32, Vec<(V3, V3)>> {
    let mut by_edge: std::collections::BTreeMap<u32, Vec<(V3, V3)>> = Default::default();
    for (pair, id) in mesh.edges.chunks_exact(2).zip(&mesh.edge_ids) {
        by_edge.entry(*id).or_default().push((v3(pair[0]), v3(pair[1])));
    }
    by_edge
}

/// The middle and radius of an edge if it is a whole circle, and the way it faces.
fn round_edge(pieces: &[(V3, V3)]) -> Option<(V3, f64, V3)> {
    let (first, last) = (pieces[0].0, pieces[pieces.len() - 1].1);
    if pieces.len() < 8 || dot(sub(first, last), sub(first, last)).sqrt() >= 1e-6 {
        return None;
    }
    let (a, b, c) = (pieces[0].0, pieces[pieces.len() / 3].0, pieces[2 * pieces.len() / 3].0);
    let (ab, ac) = (sub(b, a), sub(c, a));
    let n = cross(ab, ac);
    let n2 = dot(n, n).max(1e-18);
    let (x, y) = (cross(n, ab), cross(ac, n));
    let centre = [0, 1, 2].map(|k| a[k] + (x[k] * dot(ac, ac) + y[k] * dot(ab, ab)) / (2.0 * n2));
    let radius = dot(sub(a, centre), sub(a, centre)).sqrt();
    pieces.iter().all(|p| (dot(sub(p.0, centre), sub(p.0, centre)).sqrt() - radius).abs() < radius * 3e-3 + 1e-4).then_some((centre, radius, unit(n)))
}

/// The middle and radius of a round edge, by its number.
pub fn round(mesh: &RenderMesh, edge: u32) -> Option<(V3, f64)> {
    round_edge(edge_pieces(mesh).get(&edge)?).map(|(centre, radius, _)| (centre, radius))
}

/// How many edges a part has: a different number says its shape changed, not only its sizes.
pub fn edge_count(mesh: &RenderMesh) -> usize {
    mesh.edge_ids.iter().collect::<std::collections::BTreeSet<_>>().len()
}

/// The ends of the outlines of each curved face as a view sees them, in the order they are counted in.
fn outline_ends(mesh: &RenderMesh, look: Look) -> std::collections::BTreeMap<u32, Vec<V3>> {
    let toward = look.basis().2;
    let front = |normal: V3| dot(normal, toward) > 1e-6;
    let key = |p: V3| [(p[0] * 2000.0).round() as i64, (p[1] * 2000.0).round() as i64, (p[2] * 2000.0).round() as i64];
    let mut met: std::collections::BTreeMap<u32, HashMap<[i64; 3], (V3, usize)>> = Default::default();
    for (a, b, one, other, face) in outline_candidates(mesh) {
        if front(one) != front(other) {
            for p in [a, b] {
                met.entry(face).or_default().entry(key(p)).or_insert((p, 0)).1 += 1;
            }
        }
    }
    met.into_iter().map(|(face, points)| {
        let mut ends: Vec<V3> = points.into_values().filter(|(_, times)| *times == 1).map(|(p, _)| p).collect();
        // Across the view, then up it, then by depth: an order that a change of size leaves alone.
        let place = |p: &V3| {
            let (q, depth) = look.flat(*p);
            [(q[0] * 1e4).round(), (q[1] * 1e4).round(), (depth * 1e4).round()]
        };
        ends.sort_by(|a, b| place(a).partial_cmp(&place(b)).unwrap_or(std::cmp::Ordering::Equal));
        (face, ends)
    }).collect()
}

/// What in the model is at a point, for a dimension in a view looking `look` to hold on to.
pub fn hold_at(mesh: &RenderMesh, look: Look, point: V3) -> Option<Hold> {
    let near = |p: V3| dot(sub(p, point), sub(p, point)) < 1e-6;
    for (edge, pieces) in edge_pieces(mesh) {
        match round_edge(&pieces) {
            Some((centre, _, axis)) if near(centre) => return Some(Hold::Centre { edge, axis }),
            Some((.., axis)) if near(pieces[0].0) => return Some(Hold::Rim { edge, axis }),
            Some(_) => {}
            None if near(pieces[0].0) => return Some(Hold::End { edge, last: false, along: unit(sub(pieces[0].1, pieces[0].0)) }),
            None if near(pieces[pieces.len() - 1].1) => {
                let piece = pieces[pieces.len() - 1];
                return Some(Hold::End { edge, last: true, along: unit(sub(piece.0, piece.1)) });
            }
            None => {}
        }
    }
    for (face, ends) in outline_ends(mesh, look) {
        if let Some(nth) = ends.iter().position(|p| near(*p)) {
            return Some(Hold::Outline { face, nth: nth as u32, of: ends.len() as u32 });
        }
    }
    None
}

/// Where a held point is after the part changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Followed {
    /// It is there, and it is the same thing.
    Sure(V3, Hold),
    /// The part changed shape; this is the edge that looks like the one it held.
    Check(V3, Hold),
    Lost,
}

/// Find what a dimension's point held, in the part as it is now. `was` is where the point last was. With
/// `same_shape` (the part has the edges it had) the edge of the same number is the same edge, wherever it has
/// moved to. When the shape changed, numbers may have shifted: an edge that is still exactly where the point was,
/// running the same way, is taken without question; failing that, the edge of the old number is taken if it
/// still runs the same way, and marked to be checked; otherwise the point is lost.
pub fn follow(mesh: &RenderMesh, look: Look, hold: Hold, was: V3, same_shape: bool) -> Followed {
    let pieces = edge_pieces(mesh);
    let near = |p: V3| dot(sub(p, was), sub(p, was)) < 1e-6;
    let same_way = |a: V3, b: V3| dot(a, a) < 0.5 || dot(a, b) > 0.999;
    let same_axis = |a: V3, b: V3| dot(a, a) < 0.5 || dot(a, b).abs() > 0.999;
    let end_of = |edge: u32, last: bool| {
        let p = pieces.get(&edge).filter(|p| round_edge(p).is_none())?;
        let piece = if last { p[p.len() - 1] } else { p[0] };
        Some(if last { (piece.1, unit(sub(piece.0, piece.1))) } else { (piece.0, unit(sub(piece.1, piece.0))) })
    };
    match hold {
        Hold::End { edge, last, along } => {
            let by_number = end_of(edge, last);
            if same_shape {
                return by_number.map_or(Followed::Lost, |(p, way)| Followed::Sure(p, Hold::End { edge, last, along: way }));
            }
            for (&other, _) in &pieces {
                for at_last in [false, true] {
                    if let Some((p, way)) = end_of(other, at_last).filter(|(p, way)| near(*p) && same_way(along, *way)) {
                        return Followed::Sure(p, Hold::End { edge: other, last: at_last, along: way });
                    }
                }
            }
            match by_number {
                Some((p, way)) if same_way(along, way) => Followed::Check(p, Hold::End { edge, last, along: way }),
                _ => Followed::Lost,
            }
        }
        Hold::Centre { edge, axis } | Hold::Rim { edge, axis } => {
            let rim = matches!(hold, Hold::Rim { .. });
            let again = |edge: u32, axis: V3| if rim { Hold::Rim { edge, axis } } else { Hold::Centre { edge, axis } };
            let point_of = |edge: u32| {
                let p = pieces.get(&edge)?;
                let (centre, _, axis) = round_edge(p)?;
                Some((if rim { p[0].0 } else { centre }, axis))
            };
            let by_number = point_of(edge);
            if same_shape {
                return by_number.map_or(Followed::Lost, |(p, now)| Followed::Sure(p, again(edge, now)));
            }
            for (&other, _) in &pieces {
                if let Some((p, now)) = point_of(other).filter(|(p, now)| near(*p) && same_axis(axis, *now)) {
                    return Followed::Sure(p, again(other, now));
                }
            }
            match by_number {
                Some((p, now)) if same_axis(axis, now) => Followed::Check(p, again(edge, now)),
                _ => Followed::Lost,
            }
        }
        Hold::Outline { face, nth, of } => {
            let ends = outline_ends(mesh, look);
            if !same_shape {
                // The same outline end still exactly where it was, whatever its face is called now.
                for (other, points) in &ends {
                    if let Some(found) = points.iter().position(|p| near(*p)) {
                        return Followed::Sure(points[found], Hold::Outline { face: *other, nth: found as u32, of: points.len() as u32 });
                    }
                }
            }
            match ends.get(&face).filter(|points| points.len() == of as usize).and_then(|points| points.get(nth as usize)) {
                Some(p) if same_shape => Followed::Sure(*p, hold),
                Some(p) => Followed::Check(*p, hold),
                None => Followed::Lost,
            }
        }
        Hold::Drawn { .. } => Followed::Lost,
    }
}

/// A measurement shown on the sheet.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Dimension {
    /// The view it measures in. Without one it measures what is drawn on the sheet itself, in mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
    /// The two points measured between: in the model for a view, on the sheet (z = 0) otherwise.
    pub a: V3,
    pub b: V3,
    #[serde(default)]
    pub kind: DimKind,
    /// How far the dimension line stands off the points, in mm on the paper: above for a horizontal dimension,
    /// to the right for a vertical one. Negative is the other side.
    #[serde(default = "standoff")]
    pub offset: f64,
    /// The third point of an angle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c: Option<V3>,
    /// What `a`, `b` and `c` hold on to in the model. The points are brought up to date from these.
    #[serde(default, skip_serializing_if = "no_holds")]
    pub hold: [Option<Hold>; 3],
    /// Tolerance above and below the size, both given as positive numbers. Equal ones read ±.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub plus: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub minus: f64,
    /// A fit or note after the size, such as H7.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fit: String,
    /// Words before the size, such as 2×.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    /// How many edges the part had when the points were last found, to tell a change of shape from a change of size.
    #[serde(default, skip_serializing_if = "edges_unknown")]
    pub edges: usize,
    /// Whether the dimension needs looking at after the part changed.
    #[serde(default, skip_serializing_if = "no_doubt")]
    pub doubt: Doubt,
}

fn edges_unknown(n: &usize) -> bool {
    *n == 0
}

fn no_holds(h: &[Option<Hold>; 3]) -> bool {
    h.iter().all(Option::is_none)
}

impl Default for Dimension {
    fn default() -> Self {
        Dimension { view: None, a: [0.0; 3], b: [0.0; 3], kind: DimKind::default(), offset: standoff(), c: None, hold: [None; 3], plus: 0.0, minus: 0.0, fit: String::new(), prefix: String::new(), edges: 0, doubt: Doubt::None }
    }
}

impl Dimension {
    /// What the dimension says for a measured size.
    pub fn label(&self, value: f64) -> String {
        let mut text = String::new();
        if !self.prefix.trim().is_empty() {
            text.push_str(self.prefix.trim());
            text.push(' ');
        }
        text.push_str(match self.kind {
            DimKind::Diameter => "Ø",
            DimKind::Radius => "R",
            _ => "",
        });
        text.push_str(&number(value));
        if self.kind == DimKind::Angle {
            text.push('°');
        }
        if self.plus > 0.0 || self.minus > 0.0 {
            if (self.plus - self.minus).abs() < 1e-9 {
                text.push_str(&format!(" ±{}", number(self.plus)));
            } else {
                text.push_str(&format!(" +{}/-{}", number(self.plus), number(self.minus)));
            }
        }
        if !self.fit.trim().is_empty() {
            text.push(' ');
            text.push_str(self.fit.trim());
        }
        text
    }
}

fn standoff() -> f64 {
    10.0
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Note {
    pub at: P2,
    pub text: String,
    #[serde(default = "note_size")]
    pub size: f64,
}

fn note_size() -> f64 {
    3.5
}

/// A numbered circle with a leader to a part of an assembly, matching its row in the parts list.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Balloon {
    pub view: String,
    /// Which part of the assembly, counting from 0.
    pub part: usize,
    /// Where on the sheet the circle is.
    pub at: P2,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Pen {
    /// Outlines.
    #[default]
    Thick,
    Thin,
    /// Dashed.
    Hidden,
    /// Long and short dashes: centre lines.
    Centre,
}

/// Something drawn straight onto the sheet, in mm from its bottom left.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Entity {
    Line {
        a: P2,
        b: P2,
        #[serde(default)]
        pen: Pen,
    },
    Circle {
        center: P2,
        radius: f64,
        #[serde(default)]
        pen: Pen,
    },
    /// Anticlockwise from `from` to `to`, in degrees.
    Arc {
        center: P2,
        radius: f64,
        from: f64,
        to: f64,
        #[serde(default)]
        pen: Pen,
    },
    Text {
        at: P2,
        text: String,
        #[serde(default = "note_size")]
        size: f64,
    },
}

// --- what a view shows -----------------------------------------------------------

/// A model seen from one side: its edges as they fall on the paper, in model units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Projection {
    pub visible: Vec<[P2; 2]>,
    pub hidden: Vec<[P2; 2]>,
    /// Where a section cuts through material: the outline of the cut and its hatching.
    pub cut: Vec<[P2; 2]>,
    pub hatch: Vec<[P2; 2]>,
    pub low: P2,
    pub high: P2,
    /// Corners of the model, to measure between: where each falls, and where it is in the model.
    pub corners: Vec<(P2, V3)>,
    /// Round edges seen face on: centre and radius on the paper, the centre in the model and a point on the circle.
    pub circles: Vec<(P2, f64, V3, V3)>,
}

fn v3(p: [f32; 3]) -> V3 {
    [p[0] as f64, p[1] as f64, p[2] as f64]
}

/// The lines along which a curved face may show an outline: shared by two triangles of one face that do not lie flat together.
fn outline_candidates(mesh: &RenderMesh) -> Vec<(V3, V3, V3, V3, u32)> {
    let key = |p: V3| [(p[0] * 2000.0).round() as i64, (p[1] * 2000.0).round() as i64, (p[2] * 2000.0).round() as i64];
    let mut lines: HashMap<([i64; 3], [i64; 3], u32), (V3, V3, Vec<V3>, u32)> = HashMap::new();
    for (i, t) in mesh.indices.chunks_exact(3).enumerate() {
        let c = [0, 1, 2].map(|k| v3(mesh.positions[t[k] as usize]));
        let normal = unit(cross(sub(c[1], c[0]), sub(c[2], c[0])));
        if dot(normal, normal) < 0.5 {
            continue;
        }
        let face = mesh.triangle_faces.get(i).copied().unwrap_or(0);
        for k in 0..3 {
            let (a, b) = (c[k], c[(k + 1) % 3]);
            let (ka, kb) = (key(a), key(b));
            let ends = if ka <= kb { (ka, kb, face) } else { (kb, ka, face) };
            lines.entry(ends).or_insert((a, b, vec![], face)).2.push(normal);
        }
    }
    lines.into_values().filter_map(|(a, b, sides, face)| match sides.as_slice() {
        [one, other] if dot(*one, *other) < 0.99995 => Some((a, b, *one, *other, face)),
        _ => None,
    }).collect()
}

/// The outlines of curved faces seen along `toward`: the facet edges with a facet facing the eye on one side and
/// one that does not on the other. A facet seen exactly edge on (the far side of a cylinder cut into an even number
/// of facets has one) counts as facing away, whatever sign rounding gives it; taking the sign as it comes loses
/// that outline, or draws it twice.
fn outlines(mesh: &RenderMesh, toward: V3) -> Vec<(V3, V3)> {
    let front = |normal: V3| dot(normal, toward) > 1e-6;
    outline_candidates(mesh).into_iter().filter(|(_, _, one, other, _)| front(*one) != front(*other)).map(|(a, b, ..)| (a, b)).collect()
}

/// Triangles laid flat, in a grid, to ask quickly what covers a point of the paper.
struct Cover {
    triangles: Vec<([P2; 3], [f64; 3])>,
    cells: Vec<Vec<u32>>,
    low: P2,
    size: f64,
    across: usize,
    down: usize,
}

impl Cover {
    fn new(triangles: Vec<([P2; 3], [f64; 3])>) -> Self {
        let (mut low, mut high) = ([f64::MAX; 2], [f64::MIN; 2]);
        for (corners, _) in &triangles {
            for c in corners {
                for k in 0..2 {
                    low[k] = low[k].min(c[k]);
                    high[k] = high[k].max(c[k]);
                }
            }
        }
        if triangles.is_empty() {
            (low, high) = ([0.0; 2], [1.0; 2]);
        }
        let size = ((high[0] - low[0]).max(high[1] - low[1]) / 96.0).max(1e-6);
        let (across, down) = (((high[0] - low[0]) / size) as usize + 1, ((high[1] - low[1]) / size) as usize + 1);
        let mut cells = vec![vec![]; across * down];
        for (i, (c, _)) in triangles.iter().enumerate() {
            let cell = |v: f64, k: usize, most: usize| (((v - low[k]) / size) as usize).min(most - 1);
            let (x0, x1) = (cell(c[0][0].min(c[1][0]).min(c[2][0]), 0, across), cell(c[0][0].max(c[1][0]).max(c[2][0]), 0, across));
            let (y0, y1) = (cell(c[0][1].min(c[1][1]).min(c[2][1]), 1, down), cell(c[0][1].max(c[1][1]).max(c[2][1]), 1, down));
            for y in y0..=y1 {
                for x in x0..=x1 {
                    cells[y * across + x].push(i as u32);
                }
            }
        }
        Self { triangles, cells, low, size, across, down }
    }

    /// Whether something stands between the viewer and a point at this place and depth.
    fn hides(&self, at: P2, depth: f64, slack: f64) -> bool {
        let (x, y) = ((at[0] - self.low[0]) / self.size, (at[1] - self.low[1]) / self.size);
        if x < 0.0 || y < 0.0 || x as usize >= self.across || y as usize >= self.down {
            return false;
        }
        self.cells[y as usize * self.across + x as usize].iter().any(|i| {
            let (c, depths) = &self.triangles[*i as usize];
            let area = (c[1][0] - c[0][0]) * (c[2][1] - c[0][1]) - (c[2][0] - c[0][0]) * (c[1][1] - c[0][1]);
            if area.abs() < 1e-12 {
                return false;
            }
            let u = ((at[0] - c[0][0]) * (c[2][1] - c[0][1]) - (c[2][0] - c[0][0]) * (at[1] - c[0][1])) / area;
            let v = ((c[1][0] - c[0][0]) * (at[1] - c[0][1]) - (at[0] - c[0][0]) * (c[1][1] - c[0][1])) / area;
            u >= -1e-9 && v >= -1e-9 && u + v <= 1.0 + 1e-9 && depths[0] + u * (depths[1] - depths[0]) + v * (depths[2] - depths[0]) > depth + slack
        })
    }
}

/// The part of a line no nearer the viewer than `depth`, if any.
fn behind(a: V3, b: V3, toward: V3, depth: f64) -> Option<(V3, V3)> {
    let (da, db) = (dot(a, toward) - depth, dot(b, toward) - depth);
    match (da <= 1e-9, db <= 1e-9) {
        (true, true) => Some((a, b)),
        (false, false) => None,
        (true, false) => Some((a, mix(a, b, da / (da - db)))),
        (false, true) => Some((mix(a, b, da / (da - db)), b)),
    }
}

/// See a model from one side. `hidden` asks for the edges behind others too; `cut` makes it a section at that depth.
pub fn project(mesh: &RenderMesh, look: Look, hidden: bool, cut: Option<f64>) -> Projection {
    let (_, _, toward) = look.basis();
    let flat = |p: V3| look.flat(p);
    let mut out = Projection::default();

    // The surface that can hide things, cut back to the section plane if there is one.
    let mut cover = vec![];
    let mut cut_lines: Vec<(V3, V3)> = vec![];
    for t in mesh.indices.chunks_exact(3) {
        let c = [0, 1, 2].map(|k| v3(mesh.positions[t[k] as usize]));
        let mut kept: Vec<V3> = c.to_vec();
        if let Some(depth) = cut {
            // Keep what is at or behind the plane; note where the plane crosses.
            let side: Vec<f64> = c.iter().map(|p| dot(*p, toward) - depth).collect();
            if side.iter().all(|s| *s > 1e-9) {
                continue;
            }
            if side.iter().any(|s| *s > 1e-9) {
                kept.clear();
                let mut crossing = vec![];
                for k in 0..3 {
                    let (p, q, sp, sq) = (c[k], c[(k + 1) % 3], side[k], side[(k + 1) % 3]);
                    if sp <= 1e-9 {
                        kept.push(p);
                    }
                    if (sp <= 1e-9) != (sq <= 1e-9) {
                        let at = mix(p, q, sp / (sp - sq));
                        kept.push(at);
                        crossing.push(at);
                    }
                }
                if let [p, q] = crossing.as_slice() {
                    cut_lines.push((*p, *q));
                }
            }
        }
        for k in 1..kept.len().saturating_sub(1) {
            let corners = [kept[0], kept[k], kept[k + 1]];
            cover.push((corners.map(|p| flat(p).0), corners.map(|p| flat(p).1)));
        }
    }
    let cover = Cover::new(cover);

    // Every line that could be drawn: the model's edges, and the outlines of its curved faces from here.
    let mut lines: Vec<(V3, V3)> = mesh.edges.chunks_exact(2).map(|p| (v3(p[0]), v3(p[1]))).collect();
    let rims = outlines(mesh, toward);
    lines.extend(rims.iter().copied());
    if let Some(depth) = cut {
        lines = lines.into_iter().filter_map(|(a, b)| behind(a, b, toward, depth)).collect();
    }

    let (mut low, mut high) = ([f64::MAX; 2], [f64::MIN; 2]);
    for (a, b) in lines.iter().chain(&cut_lines) {
        for p in [flat(*a).0, flat(*b).0] {
            for k in 0..2 {
                low[k] = low[k].min(p[k]);
                high[k] = high[k].max(p[k]);
            }
        }
    }
    if lines.is_empty() && cut_lines.is_empty() {
        return out;
    }
    let span = gap(low, high).max(1e-6);
    // Points this close are one point; a surface this little in front of a line is the line's own.
    let (near, slack) = (span * 2e-4, span * 1.5e-3 + 0.02);
    let piece = span / 300.0;

    // The cut face hides what is behind it, though the model has no surface there.
    let cap: Vec<[P2; 2]> = cut_lines.iter().map(|(a, b)| [flat(*a).0, flat(*b).0]).collect();
    let behind_the_cut = |p: P2, depth: f64| {
        cut.is_some_and(|at| depth < at - slack) && cap.iter().filter(|l| (l[0][1] > p[1]) != (l[1][1] > p[1]) && p[0] < l[0][0] + (p[1] - l[0][1]) / (l[1][1] - l[0][1]) * (l[1][0] - l[0][0])).count() % 2 == 1
    };

    // Each line in short pieces: seen, or behind something.
    let (mut seen, mut unseen): (Vec<[P2; 2]>, Vec<[P2; 2]>) = (vec![], vec![]);
    for (a, b) in &lines {
        let ((fa, da), (fb, db)) = (flat(*a), flat(*b));
        let length = gap(fa, fb);
        if length < near {
            continue; // seen end on
        }
        let steps = ((length / piece).ceil() as usize).clamp(1, 400);
        let mut run: Option<(bool, f64)> = None;
        let at = |t: f64| [fa[0] + (fb[0] - fa[0]) * t, fa[1] + (fb[1] - fa[1]) * t];
        for k in 0..=steps {
            let state = if k < steps {
                let t = (k as f64 + 0.5) / steps as f64;
                Some(cover.hides(at(t), da + (db - da) * t, slack) || behind_the_cut(at(t), da + (db - da) * t))
            } else {
                None
            };
            match (run, state) {
                (Some((was, _)), Some(now)) if was == now => {}
                (previous, now) => {
                    if let Some((was, from)) = previous {
                        let line = [at(from), at(k as f64 / steps as f64)];
                        if was {
                            unseen.push(line)
                        } else {
                            seen.push(line)
                        }
                    }
                    run = now.map(|n| (n, k as f64 / steps as f64));
                }
            }
        }
    }

    // What the cut passes through: always in front, so always seen.
    out.cut = cut_lines.iter().map(|(a, b)| [flat(*a).0, flat(*b).0]).filter(|l| gap(l[0], l[1]) > near * 0.1).collect();

    // The same line seen twice (a front and a back edge in line) is drawn once, and a hidden line under a seen one not at all.
    let tidy = |p: P2| ((p[0] / near).round() as i64, (p[1] / near).round() as i64);
    let mut have = std::collections::HashSet::new();
    let mut once = |lines: Vec<[P2; 2]>| -> Vec<[P2; 2]> {
        lines.into_iter().filter(|l| {
            let (a, b) = (tidy(l[0]), tidy(l[1]));
            have.insert(if a <= b { (a, b) } else { (b, a) })
        }).collect()
    };
    out.cut = once(std::mem::take(&mut out.cut));
    out.visible = once(seen);
    if hidden {
        let on_a_seen_line = |p: P2| {
            out.visible.iter().chain(&out.cut).any(|l| {
                let (ab, ap) = ([l[1][0] - l[0][0], l[1][1] - l[0][1]], [p[0] - l[0][0], p[1] - l[0][1]]);
                let len2 = ab[0] * ab[0] + ab[1] * ab[1];
                let t = if len2 < 1e-18 { 0.0 } else { ((ap[0] * ab[0] + ap[1] * ab[1]) / len2).clamp(0.0, 1.0) };
                gap(p, [l[0][0] + ab[0] * t, l[0][1] + ab[1] * t]) < near * 2.0
            })
        };
        out.hidden = once(unseen).into_iter().filter(|l| !on_a_seen_line([(l[0][0] + l[1][0]) / 2.0, (l[0][1] + l[1][1]) / 2.0])).collect();
    }

    // Hatching: lines at 45°, wherever they lie inside the outline of the cut.
    if !out.cut.is_empty() {
        let turn = |p: P2| [(p[0] + p[1]) * std::f64::consts::FRAC_1_SQRT_2, (p[1] - p[0]) * std::f64::consts::FRAC_1_SQRT_2];
        let back = |p: P2| [(p[0] - p[1]) * std::f64::consts::FRAC_1_SQRT_2, (p[0] + p[1]) * std::f64::consts::FRAC_1_SQRT_2];
        let turned: Vec<[P2; 2]> = out.cut.iter().map(|l| [turn(l[0]), turn(l[1])]).collect();
        let (bottom, top) = turned.iter().flatten().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p[1]), hi.max(p[1])));
        let spacing = (span / 60.0).max(1e-3);
        let mut v = (bottom / spacing).floor() * spacing + spacing * 0.5;
        while v < top {
            let mut crossings: Vec<f64> = turned.iter().filter(|l| (l[0][1] <= v) != (l[1][1] <= v)).map(|l| l[0][0] + (l[1][0] - l[0][0]) * (v - l[0][1]) / (l[1][1] - l[0][1])).collect();
            crossings.sort_by(f64::total_cmp);
            for pair in crossings.chunks_exact(2) {
                if pair[1] - pair[0] > near {
                    out.hatch.push([back([pair[0], v]), back([pair[1], v])]);
                }
            }
            v += spacing;
        }
    }

    // Places to measure from: the ends of edges, and circles seen face on.
    let by_edge = edge_pieces(mesh);
    for pieces in by_edge.values() {
        let (first, last) = (pieces[0].0, pieces[pieces.len() - 1].1);
        let closed = dot(sub(first, last), sub(first, last)).sqrt() < 1e-6;
        if closed && pieces.len() >= 8 {
            // A circle, if every point is one radius from the middle, and it faces the viewer.
            let a = pieces[0].0;
            let (round, centre, radius, n) = match round_edge(pieces) {
                Some((centre, radius, n)) => (true, centre, radius, n),
                None => (false, [0.0; 3], 0.0, [0.0; 3]),
            };
            if round && dot(unit(n), toward).abs() > 0.999 && cut.is_none_or(|depth| dot(centre, toward) <= depth + 1e-6) {
                // Two rims of one hole fall on each other: keep the one nearer the viewer.
                let at = flat(centre).0;
                match out.circles.iter_mut().find(|c| gap(c.0, at) < near && (c.1 - radius).abs() < near) {
                    Some(same) if dot(centre, toward) > dot(same.2, toward) => *same = (at, radius, centre, a),
                    Some(_) => {}
                    None => out.circles.push((at, radius, centre, a)),
                }
            }
        } else if !closed {
            for end in [first, last] {
                if cut.is_some_and(|depth| dot(end, toward) > depth + 1e-6) {
                    continue;
                }
                let at = flat(end).0;
                if !out.corners.iter().any(|(have, _)| gap(*have, at) < near) {
                    out.corners.push((at, end));
                }
            }
        }
    }
    // The ends of the outlines of curved faces can be measured from too: the far side of a round end, the side of
    // a boss. They belong to this view alone, so a dimension on one does not follow the part.
    let key = |p: V3| [(p[0] * 2000.0).round() as i64, (p[1] * 2000.0).round() as i64, (p[2] * 2000.0).round() as i64];
    let mut met: HashMap<[i64; 3], (V3, usize)> = HashMap::new();
    for (a, b) in &rims {
        for p in [*a, *b] {
            met.entry(key(p)).or_insert((p, 0)).1 += 1;
        }
    }
    let mut ends: Vec<V3> = met.into_values().filter(|(_, times)| *times == 1).map(|(p, _)| p).collect();
    ends.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    for end in ends {
        if cut.is_some_and(|depth| dot(end, toward) > depth + 1e-6) {
            continue;
        }
        let at = flat(end).0;
        if !out.corners.iter().any(|(have, _)| gap(*have, at) < near) {
            out.corners.push((at, end));
        }
    }
    (out.low, out.high) = (low, high);
    out
}

// --- the sheet as plain marks ------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stroke {
    /// Outlines of what is seen.
    Visible,
    /// Edges behind others: dashed.
    Hidden,
    /// Dimension lines, leaders, hatching, the parts list.
    Thin,
    /// Centre lines: long and short dashes.
    Centre,
    /// The border of the sheet and the title block.
    Frame,
}

impl Stroke {
    /// Width on the paper in mm.
    pub fn width(self) -> f64 {
        match self {
            Stroke::Visible => 0.5,
            Stroke::Frame => 0.7,
            Stroke::Hidden => 0.25,
            Stroke::Thin | Stroke::Centre => 0.18,
        }
    }

    /// Dashes and gaps in mm, if it is not a solid line.
    pub fn dashes(self) -> &'static [f64] {
        match self {
            Stroke::Hidden => &[2.5, 1.2],
            Stroke::Centre => &[8.0, 1.5, 1.5, 1.5],
            _ => &[],
        }
    }

    fn layer(self) -> &'static str {
        match self {
            Stroke::Visible => "VISIBLE",
            Stroke::Hidden => "HIDDEN",
            Stroke::Thin => "DIMENSIONS",
            Stroke::Centre => "CENTRE",
            Stroke::Frame => "FRAME",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Anchor {
    Left,
    Middle,
    Right,
}

/// One mark on the sheet, in mm from its bottom left.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Line { a: P2, b: P2, stroke: Stroke },
    Circle { center: P2, radius: f64, stroke: Stroke },
    /// Anticlockwise from `from` to `to`, in degrees.
    Arc { center: P2, radius: f64, from: f64, to: f64, stroke: Stroke },
    /// Text standing on `at`, `size` mm tall.
    Text { at: P2, text: String, size: f64, anchor: Anchor },
    /// A filled arrowhead with its tip at `tip`, pointing along `along` (a unit direction).
    Arrow { tip: P2, along: P2 },
}

/// A whole drawing as marks, ready to draw or write out.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Page {
    pub width: f64,
    pub height: f64,
    pub marks: Vec<Mark>,
    /// For each view: its id, and the rectangle it covers on the sheet.
    pub views: Vec<(String, P2, P2)>,
    /// Things that could not be shown, and why: a view whose part is missing, a dimension whose view is gone.
    pub problems: Vec<String>,
}

/// What a drawing needs to know about each thing it shows.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    pub projection: Projection,
    /// For an assembly: each part's name and where its middle falls in this view, to number them.
    pub parts: Vec<(String, P2)>,
}

/// How wide a run of text is, near enough to place it.
pub fn text_width(text: &str, size: f64) -> f64 {
    text.chars().map(|c| if c.is_ascii_uppercase() || c.is_ascii_digit() { 0.62 } else if matches!(c, 'i' | 'l' | '.' | ',' | ':' | ' ' | '\'' | '1') { 0.3 } else { 0.52 }).sum::<f64>() * size
}

fn number(v: f64) -> String {
    let rounded = (v * 100.0).round() / 100.0;
    let text = format!("{rounded:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The scale as it is written: 1:2, 5:1.
pub fn scale_text(scale: f64) -> String {
    if scale >= 1.0 {
        format!("{}:1", number(scale))
    } else {
        format!("1:{}", number(1.0 / scale))
    }
}

/// Where a view puts a point of its model on the sheet.
pub fn on_sheet(view: &View, projection: &Projection, model: V3) -> P2 {
    view.place(projection, view.look.flat(model).0)
}

/// A dimension as marks: two points on the sheet, what to say, and how far off to stand.
fn dimension_marks(marks: &mut Vec<Mark>, a: P2, b: P2, kind: DimKind, offset: f64, label: String) {
    const TEXT: f64 = 3.0;
    match kind {
        DimKind::Diameter | DimKind::Radius => {
            // `a` is the centre, `b` on the circle. The leader runs out from the circle through `b`.
            let radius = gap(a, b);
            let out = if radius < 1e-9 { [1.0, 0.0] } else { [(b[0] - a[0]) / radius, (b[1] - a[1]) / radius] };
            let reach = offset.abs().max(4.0);
            let end = [b[0] + out[0] * reach, b[1] + out[1] * reach];
            let from = if kind == DimKind::Diameter { [a[0] - out[0] * radius, a[1] - out[1] * radius] } else { a };
            marks.push(Mark::Line { a: from, b: end, stroke: Stroke::Thin });
            marks.push(Mark::Arrow { tip: b, along: [-out[0], -out[1]] });
            if kind == DimKind::Diameter {
                marks.push(Mark::Arrow { tip: from, along: out });
            }
            let shelf = if out[0] >= 0.0 { 1.0 } else { -1.0 };
            let width = text_width(&label, TEXT);
            marks.push(Mark::Line { a: end, b: [end[0] + shelf * (width + 1.5), end[1]], stroke: Stroke::Thin });
            marks.push(Mark::Text { at: [end[0] + shelf * (width / 2.0 + 0.75), end[1] + 0.8], text: label, size: TEXT, anchor: Anchor::Middle });
        }
        _ => {
            // The direction measured along, and the direction the dimension line is pushed out.
            let along: P2 = match kind {
                DimKind::Horizontal => [1.0, 0.0],
                DimKind::Vertical => [0.0, 1.0],
                _ => {
                    let l = gap(a, b).max(1e-9);
                    [(b[0] - a[0]) / l, (b[1] - a[1]) / l]
                }
            };
            // A positive offset is above a level dimension and to the right of an upright one.
            let out: P2 = if kind == DimKind::Vertical { [1.0, 0.0] } else { [-along[1], along[0]] };
            // The line stands `offset` beyond whichever point is further out.
            let reach = |p: P2| p[0] * out[0] + p[1] * out[1];
            let level = if offset >= 0.0 { reach(a).max(reach(b)) + offset } else { reach(a).min(reach(b)) + offset };
            let foot = |p: P2| [p[0] + out[0] * (level - reach(p)), p[1] + out[1] * (level - reach(p))];
            let (fa, fb) = (foot(a), foot(b));
            let side = if offset >= 0.0 { 1.0 } else { -1.0 };
            for (p, f) in [(a, fa), (b, fb)] {
                // Extension lines start a little off the point and run a little past the dimension line.
                marks.push(Mark::Line { a: [p[0] + out[0] * side, p[1] + out[1] * side], b: [f[0] + out[0] * side * 1.5, f[1] + out[1] * side * 1.5], stroke: Stroke::Thin });
            }
            marks.push(Mark::Line { a: fa, b: fb, stroke: Stroke::Thin });
            let run = gap(fa, fb).max(1e-9);
            let dir = [(fb[0] - fa[0]) / run, (fb[1] - fa[1]) / run];
            marks.push(Mark::Arrow { tip: fa, along: [-dir[0], -dir[1]] });
            marks.push(Mark::Arrow { tip: fb, along: dir });
            let middle = [(fa[0] + fb[0]) / 2.0, (fa[1] + fb[1]) / 2.0];
            // Above a level line; beside an upright one.
            let at = if along[1].abs() > 0.7 { [middle[0] - 1.0 - text_width(&label, TEXT) / 2.0, middle[1] - TEXT * 0.35] } else { [middle[0], middle[1] + 0.9] };
            marks.push(Mark::Text { at, text: label, size: TEXT, anchor: Anchor::Middle });
        }
    }
}

/// The two directions of an angle from its corner, in degrees anticlockwise, the short way round from the first.
pub fn angle_span(a: P2, b: P2, c: P2) -> (f64, f64) {
    let turn = |p: P2| (p[1] - a[1]).atan2(p[0] - a[0]).to_degrees();
    let (from, to) = (turn(b), turn(c));
    let sweep = (to - from).rem_euclid(360.0);
    if sweep <= 180.0 { (from, from + sweep) } else { (to, to + 360.0 - sweep) }
}

/// An angle as marks: an arc about the corner `a`, `radius` mm out, between the directions to `b` and `c`.
fn angle_marks(marks: &mut Vec<Mark>, a: P2, b: P2, c: P2, radius: f64, label: String) {
    const TEXT: f64 = 3.0;
    let radius = radius.abs().max(4.0);
    let (from, to) = angle_span(a, b, c);
    let on = |degrees: f64, r: f64| [a[0] + r * degrees.to_radians().cos(), a[1] + r * degrees.to_radians().sin()];
    // Each side is carried out to the arc if it stops short of it.
    for (p, turn) in [(b, (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees()), (c, (c[1] - a[1]).atan2(c[0] - a[0]).to_degrees())] {
        if gap(a, p) < radius + 1.5 {
            marks.push(Mark::Line { a: on(turn, gap(a, p) + 1.0), b: on(turn, radius + 1.5), stroke: Stroke::Thin });
        }
    }
    marks.push(Mark::Arc { center: a, radius, from, to, stroke: Stroke::Thin });
    let tangent = |degrees: f64, way: f64| [-degrees.to_radians().sin() * way, degrees.to_radians().cos() * way];
    marks.push(Mark::Arrow { tip: on(from, radius), along: tangent(from, -1.0) });
    marks.push(Mark::Arrow { tip: on(to, radius), along: tangent(to, 1.0) });
    let middle = on((from + to) / 2.0, radius + 1.2 + TEXT * 0.6);
    marks.push(Mark::Text { at: [middle[0], middle[1] - TEXT * 0.35], text: label, size: TEXT, anchor: Anchor::Middle });
}

/// What a dimension reads: the real size, whatever the view's scale.
pub fn measured(kind: DimKind, a: P2, b: P2, scale: f64) -> f64 {
    let real = |v: f64| v / scale;
    match kind {
        DimKind::Horizontal => real((b[0] - a[0]).abs()),
        DimKind::Vertical => real((b[1] - a[1]).abs()),
        DimKind::Aligned | DimKind::Radius => real(gap(a, b)),
        DimKind::Diameter => real(gap(a, b)) * 2.0,
        // An angle is read with `angle_span`; between two points there is none.
        DimKind::Angle => 0.0,
    }
}

/// Lay the drawing out on its sheet. `shown` gives, for each view by id, what its part looks like from there.
pub fn layout(drawing: &Drawing, shown: &HashMap<String, Shown>) -> Page {
    let [width, height] = drawing.sheet.size_mm();
    let mut page = Page { width, height, ..Default::default() };
    let marks = &mut page.marks;
    let line = |a: P2, b: P2, stroke: Stroke| Mark::Line { a, b, stroke };

    // The border, 10 mm in.
    let (l, b, r, t) = (10.0, 10.0, width - 10.0, height - 10.0);
    for (p, q) in [([l, b], [r, b]), ([r, b], [r, t]), ([r, t], [l, t]), ([l, t], [l, b])] {
        marks.push(line(p, q, Stroke::Frame));
    }

    // The title block, bottom right: title across the top, then two rows of boxes.
    let (bw, bh) = (170.0_f64.min(r - l), 30.0);
    let (bx, by) = (r - bw, b);
    marks.push(line([bx, by + bh], [r, by + bh], Stroke::Frame));
    marks.push(line([bx, by], [bx, by + bh], Stroke::Frame));
    for y in [by + 10.0, by + 20.0] {
        marks.push(line([bx, y], [r, y], Stroke::Thin));
    }
    let scales: Vec<f64> = drawing.views.iter().map(|v| v.scale).collect();
    let scale = match scales.first() {
        Some(first) if scales.iter().all(|s| (s - first).abs() < 1e-9) => scale_text(*first),
        Some(_) => "as shown".to_string(),
        None => "1:1".to_string(),
    };
    let cell = |marks: &mut Vec<Mark>, x: f64, y: f64, label: &str, value: &str| {
        marks.push(Mark::Text { at: [x + 1.5, y + 7.0], text: label.to_string(), size: 1.8, anchor: Anchor::Left });
        marks.push(Mark::Text { at: [x + 1.5, y + 2.0], text: value.to_string(), size: 3.2, anchor: Anchor::Left });
    };
    marks.push(Mark::Text { at: [bx + 1.5, by + 27.0], text: "TITLE".into(), size: 1.8, anchor: Anchor::Left });
    marks.push(Mark::Text { at: [bx + 1.5, by + 21.5], text: if drawing.title.title.is_empty() { "Untitled".into() } else { drawing.title.title.clone() }, size: 4.5, anchor: Anchor::Left });
    let thirds = [bx, bx + bw * 0.4, bx + bw * 0.7];
    for x in &thirds[1..] {
        marks.push(line([*x, by], [*x, by + 20.0], Stroke::Thin));
    }
    cell(marks, thirds[0], by + 10.0, "DRAWN BY", &drawing.title.drawn_by);
    cell(marks, thirds[1], by + 10.0, "DATE", &drawing.title.date);
    cell(marks, thirds[2], by + 10.0, "SCALE", &scale);
    cell(marks, thirds[0], by, "MATERIAL", &drawing.title.material);
    cell(marks, thirds[1], by, "DRAWING NO.", &drawing.title.number);
    cell(marks, thirds[2], by, "SHEET", &format!("{}  mm", drawing.sheet.size.to_uppercase()));

    // The views.
    for view in &drawing.views {
        let Some(shown) = shown.get(&view.id) else {
            page.problems.push(format!("The view “{}” has nothing to show: “{}” could not be read.", view.id, view.source));
            let (w, h) = (40.0, 24.0);
            for (p, q) in [([-w, -h], [w, -h]), ([w, -h], [w, h]), ([w, h], [-w, h]), ([-w, h], [-w, -h])] {
                marks.push(line([view.at[0] + p[0], view.at[1] + p[1]], [view.at[0] + q[0], view.at[1] + q[1]], Stroke::Hidden));
            }
            marks.push(Mark::Text { at: view.at, text: format!("{} not found", view.source), size: 3.0, anchor: Anchor::Middle });
            page.views.push((view.id.clone(), [view.at[0] - w, view.at[1] - h], [view.at[0] + w, view.at[1] + h]));
            continue;
        };
        let p = &shown.projection;
        let middle = view.middle(p);
        let place = |q: P2| view.place(p, q);
        let ring = view.detail.map(|d| d.radius.max(0.1));
        for (lines, stroke) in [(&p.hatch, Stroke::Thin), (&p.hidden, Stroke::Hidden), (&p.visible, Stroke::Visible), (&p.cut, Stroke::Visible)] {
            for l in lines {
                // A detail shows only what is inside its circle.
                let Some(l) = (match ring {
                    Some(radius) => within(*l, middle, radius),
                    None => Some(*l),
                }) else {
                    continue;
                };
                for piece in view.unbroken(l) {
                    marks.push(line(place(piece[0]), place(piece[1]), stroke));
                }
            }
        }
        if let Some((k, from, _, gap)) = view.gap() {
            // The two edges of the break, each a thin line with a kink in it, standing a little past the view.
            let other = 1 - k;
            let (low, high) = (view.squeeze(p.low)[other] - 3.0 / view.scale, view.squeeze(p.high)[other] + 3.0 / view.scale);
            let sheet = |along: f64, across: f64| {
                let mut q = [0.0; 2];
                (q[k], q[other]) = (along, across);
                view.place_closed(p, q)
            };
            let (mid, kink) = ((low + high) / 2.0, 1.2 / view.scale);
            for edge in [from, from + gap] {
                let points = [sheet(edge, low), sheet(edge, mid - kink), sheet(edge - kink, mid - kink / 2.0), sheet(edge + kink, mid + kink / 2.0), sheet(edge, mid + kink), sheet(edge, high)];
                for pair in points.windows(2) {
                    marks.push(line(pair[0], pair[1], Stroke::Thin));
                }
            }
        }
        if let Some(radius) = ring {
            marks.push(Mark::Circle { center: view.at, radius: radius * view.scale, stroke: Stroke::Thin });
        }
        // Centre marks on circles seen face on.
        let left_out = |c: P2| view.gap().is_some_and(|(k, from, to, _)| c[k] > from && c[k] < to);
        for (centre, radius, ..) in p.circles.iter().filter(|c| ring.is_none_or(|r| gap(c.0, middle) + c.1 < r) && !left_out(c.0)) {
            let (c, reach) = (place(*centre), radius * view.scale + 2.0);
            marks.push(line([c[0] - reach, c[1]], [c[0] + reach, c[1]], Stroke::Centre));
            marks.push(line([c[0], c[1] - reach], [c[0], c[1] + reach], Stroke::Centre));
        }
        let (low, high) = match ring {
            Some(radius) => ([view.at[0] - radius * view.scale, view.at[1] - radius * view.scale], [view.at[0] + radius * view.scale, view.at[1] + radius * view.scale]),
            None => {
                // The box round the view, which a turned view fills cornerwise.
                let corners = [p.low, [p.high[0], p.low[1]], p.high, [p.low[0], p.high[1]]].map(place);
                (corners.iter().fold([f64::MAX; 2], |m, c| [m[0].min(c[0]), m[1].min(c[1])]), corners.iter().fold([f64::MIN; 2], |m, c| [m[0].max(c[0]), m[1].max(c[1])]))
            }
        };
        // What the view is, under it.
        let letter = |id: &str| (b'A' + (drawing.views.iter().filter(|v| v.detail.is_some()).position(|v| v.id == id).unwrap_or(0) % 26) as u8) as char;
        let mut caption = if view.detail.is_some() {
            format!("Detail {}", letter(&view.id))
        } else if view.cut.is_some() && !matches!(view.look, Look::Custom { .. }) {
            format!("Section, {}", view.look.name().to_lowercase())
        } else {
            view.look.name().to_string()
        };
        // Where each detail is taken from: a circle and its letter on the views that look the same way at the same thing.
        if view.detail.is_none() {
            for other in drawing.views.iter().filter(|o| o.source == view.source && o.look == view.look && o.cut == view.cut) {
                if let Some(detail) = other.detail {
                    let (c, r) = (place(view.look.flat(detail.at).0), detail.radius * view.scale);
                    marks.push(Mark::Circle { center: c, radius: r, stroke: Stroke::Thin });
                    marks.push(Mark::Text { at: [c[0] + r * 0.75 + 2.5, c[1] + r * 0.75 + 1.0], text: letter(&other.id).to_string(), size: 3.5, anchor: Anchor::Middle });
                }
            }
        }
        if view.detail.is_some() || scales.iter().any(|s| (s - scales[0]).abs() > 1e-9) {
            caption.push_str(&format!("  ({})", scale_text(view.scale)));
        }
        // Under the view, and under any dimension that stands below it.
        let mut floor = low[1];
        for d in drawing.dimensions.iter().filter(|d| d.view.as_deref() == Some(view.id.as_str()) && d.offset < 0.0 && !matches!(d.kind, DimKind::Vertical | DimKind::Diameter | DimKind::Radius | DimKind::Angle)) {
            let (a, b) = (on_sheet(view, p, d.a), on_sheet(view, p, d.b));
            floor = floor.min(a[1].min(b[1]) + d.offset - 2.5);
        }
        marks.push(Mark::Text { at: [view.at[0], floor - 6.0], text: caption, size: 2.5, anchor: Anchor::Middle });
        page.views.push((view.id.clone(), low, high));
    }

    // Dimensions.
    for dimension in &drawing.dimensions {
        // Where its points are on the sheet, and where they are flat at full size, which is what it reads:
        // a broken view closes up on the paper, and its sizes do not.
        let (on, real): (Vec<P2>, Vec<P2>) = match &dimension.view {
            None => {
                let flat: Vec<P2> = [Some(dimension.a), Some(dimension.b), dimension.c].into_iter().flatten().map(|p| [p[0], p[1]]).collect();
                (flat.clone(), flat)
            }
            Some(id) => match (drawing.views.iter().find(|v| &v.id == id), shown.get(id)) {
                (Some(view), Some(shown)) => [Some(dimension.a), Some(dimension.b), dimension.c].into_iter().flatten().map(|p| (on_sheet(view, &shown.projection, p), view.look.flat(p).0)).unzip(),
                _ => {
                    page.problems.push(format!("A dimension belongs to the view “{id}”, which is not there."));
                    continue;
                }
            },
        };
        match (dimension.kind, on.as_slice(), real.as_slice()) {
            (DimKind::Angle, [a, b, c], [ra, rb, rc]) => {
                let (from, to) = angle_span(*ra, *rb, *rc);
                angle_marks(marks, *a, *b, *c, dimension.offset, dimension.label(to - from));
            }
            (DimKind::Angle, ..) => page.problems.push("An angle needs three points: its corner and one on each side.".to_string()),
            (kind, [a, b, ..], [ra, rb, ..]) => dimension_marks(marks, *a, *b, kind, dimension.offset, dimension.label(measured(kind, *ra, *rb, 1.0))),
            _ => {}
        }
    }

    // Dimensions that the last change of a part left in doubt are said so, on the sheet and in what is written out.
    let (check, lost) = (drawing.dimensions.iter().filter(|d| d.doubt == Doubt::Check).count(), drawing.dimensions.iter().filter(|d| d.doubt == Doubt::Lost).count());
    let some = |n: usize| if n == 1 { "1 dimension".to_string() } else { format!("{n} dimensions") };
    if lost > 0 {
        page.problems.push(format!("{} lost what {} measured when the part changed, and {} where {} last. Place {} again or delete {}.", some(lost), if lost == 1 { "it" } else { "they" }, if lost == 1 { "stands" } else { "stand" }, if lost == 1 { "it was" } else { "they were" }, if lost == 1 { "it" } else { "them" }, if lost == 1 { "it" } else { "them" }));
    }
    if check > 0 {
        page.problems.push(format!("{} followed a part that changed shape. Check that {} still what you meant.", some(check), if check == 1 { "it measures" } else { "they measure" }));
    }

    // The parts list of the first assembly view, and the balloons that point at its parts.
    let listed = drawing.views.iter().find_map(|v| shown.get(&v.id).filter(|s| !s.parts.is_empty()).map(|s| (v, s)));
    if let (Some(corner), Some((_, shown))) = (drawing.parts_list, listed) {
        // Parts of the same name are one row, counted.
        let mut rows: Vec<(String, usize)> = vec![];
        for (name, _) in &shown.parts {
            let name = part_name(name);
            match rows.iter_mut().find(|r| r.0 == name) {
                Some(row) => row.1 += 1,
                None => rows.push((name, 1)),
            }
        }
        let (row, widths) = (6.0, [12.0, 70.0, 14.0]);
        let total: f64 = widths.iter().sum();
        let (x0, top) = (corner[0] - total, corner[1]);
        let bottom = top - row * (rows.len() + 1) as f64;
        for k in 0..=rows.len() + 1 {
            let y = top - row * k as f64;
            marks.push(line([x0, y], [corner[0], y], if k <= 1 { Stroke::Frame } else { Stroke::Thin }));
        }
        let mut x = x0;
        for w in [0.0, widths[0], widths[1], widths[2]] {
            x += w;
            marks.push(line([x, top], [x, bottom], Stroke::Thin));
        }
        let texts = |marks: &mut Vec<Mark>, k: usize, cells: [&str; 3], size: f64| {
            let y = top - row * (k + 1) as f64 + 1.8;
            marks.push(Mark::Text { at: [x0 + widths[0] / 2.0, y], text: cells[0].into(), size, anchor: Anchor::Middle });
            marks.push(Mark::Text { at: [x0 + widths[0] + 2.0, y], text: cells[1].into(), size, anchor: Anchor::Left });
            marks.push(Mark::Text { at: [x0 + widths[0] + widths[1] + widths[2] / 2.0, y], text: cells[2].into(), size, anchor: Anchor::Middle });
        };
        texts(marks, 0, ["ITEM", "PART", "QTY"], 2.2);
        for (k, (name, count)) in rows.iter().enumerate() {
            texts(marks, k + 1, [&(k + 1).to_string(), name, &count.to_string()], 2.8);
        }
    }
    for balloon in &drawing.balloons {
        let found = drawing.views.iter().find(|v| v.id == balloon.view).and_then(|v| shown.get(&v.id).map(|s| (v, s)));
        let Some((view, shown)) = found else {
            page.problems.push(format!("A balloon belongs to the view “{}”, which is not there.", balloon.view));
            continue;
        };
        let Some((name, middle)) = shown.parts.get(balloon.part) else {
            page.problems.push("A balloon points at a part that is no longer in the assembly.".into());
            continue;
        };
        let p = &shown.projection;
        let centre = [(p.low[0] + p.high[0]) / 2.0, (p.low[1] + p.high[1]) / 2.0];
        let target = [view.at[0] + (middle[0] - centre[0]) * view.scale, view.at[1] + (middle[1] - centre[1]) * view.scale];
        // Its number is its row in the parts list: parts of one name share one.
        let mut names: Vec<String> = vec![];
        for (other, _) in &shown.parts {
            let other = part_name(other);
            if !names.contains(&other) {
                names.push(other);
            }
        }
        let item = names.iter().position(|n| *n == part_name(name)).map_or(0, |i| i + 1);
        let away = gap(balloon.at, target).max(1e-9);
        let dir = [(target[0] - balloon.at[0]) / away, (target[1] - balloon.at[1]) / away];
        marks.push(line([balloon.at[0] + dir[0] * 4.0, balloon.at[1] + dir[1] * 4.0], target, Stroke::Thin));
        marks.push(Mark::Circle { center: target, radius: 0.6, stroke: Stroke::Visible });
        marks.push(Mark::Circle { center: balloon.at, radius: 4.0, stroke: Stroke::Thin });
        marks.push(Mark::Text { at: [balloon.at[0], balloon.at[1] - 1.3], text: item.to_string(), size: 3.2, anchor: Anchor::Middle });
    }

    // Notes, and what is drawn by hand.
    for note in &drawing.notes {
        for (k, text) in note.text.lines().enumerate() {
            marks.push(Mark::Text { at: [note.at[0], note.at[1] - k as f64 * note.size * 1.4], text: text.to_string(), size: note.size, anchor: Anchor::Left });
        }
    }
    let pen = |pen: Pen| match pen {
        Pen::Thick => Stroke::Visible,
        Pen::Thin => Stroke::Thin,
        Pen::Hidden => Stroke::Hidden,
        Pen::Centre => Stroke::Centre,
    };
    for entity in &drawing.draft {
        marks.push(match entity {
            Entity::Line { a, b, pen: p } => Mark::Line { a: *a, b: *b, stroke: pen(*p) },
            Entity::Circle { center, radius, pen: p } => Mark::Circle { center: *center, radius: *radius, stroke: pen(*p) },
            Entity::Arc { center, radius, from, to, pen: p } => Mark::Arc { center: *center, radius: *radius, from: *from, to: *to, stroke: pen(*p) },
            Entity::Text { at, text, size } => Mark::Text { at: *at, text: text.clone(), size: *size, anchor: Anchor::Left },
        });
    }
    page
}

/// A part's name as it is listed: its file's name without the ending, or the id it has in the assembly without its number.
fn part_name(name: &str) -> String {
    let name = name.rsplit('/').next().unwrap_or(name);
    let name = name.trim_end_matches(".json").trim_end_matches(".sprocky");
    // "pin 2" and "pin" are both a pin.
    let trimmed = name.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
    if trimmed.is_empty() || trimmed.len() == name.len() {
        name.to_string()
    } else {
        trimmed.to_string()
    }
}

// --- writing it out --------------------------------------------------------------

/// An arc as short straight pieces, for where curves are not to hand.
fn arc_points(center: P2, radius: f64, from: f64, to: f64) -> Vec<P2> {
    let sweep = if to > from { to - from } else { to - from + 360.0 };
    let steps = ((sweep / 6.0).ceil() as usize).max(2);
    (0..=steps).map(|k| (from + sweep * k as f64 / steps as f64).to_radians()).map(|a| [center[0] + radius * a.cos(), center[1] + radius * a.sin()]).collect()
}

fn arrow_corners(tip: P2, along: P2) -> [P2; 3] {
    let (length, half) = (2.6, 0.5);
    let back = [tip[0] - along[0] * length, tip[1] - along[1] * length];
    [tip, [back[0] - along[1] * half, back[1] + along[0] * half], [back[0] + along[1] * half, back[1] - along[0] * half]]
}

impl Page {
    /// As a one-page PDF, true to size: lines as lines, text as text.
    pub fn to_pdf(&self) -> Vec<u8> {
        const PT: f64 = 72.0 / 25.4;
        let n = |v: f64| format!("{:.3}", v * PT);
        let mut body = String::from("1 J 1 j\n");
        let mut pen: Option<Stroke> = None;
        let mut set = |body: &mut String, stroke: Stroke| {
            if pen != Some(stroke) {
                body.push_str(&format!("{} w [{}] 0 d\n", n(stroke.width()), stroke.dashes().iter().map(|d| n(*d)).collect::<Vec<_>>().join(" ")));
                pen = Some(stroke);
            }
        };
        for mark in &self.marks {
            match mark {
                Mark::Line { a, b, stroke } => {
                    set(&mut body, *stroke);
                    body.push_str(&format!("{} {} m {} {} l S\n", n(a[0]), n(a[1]), n(b[0]), n(b[1])));
                }
                Mark::Circle { center, radius, stroke } => {
                    set(&mut body, *stroke);
                    // Four curves make a circle.
                    let k = radius * 0.5522847498;
                    let (x, y, r) = (center[0], center[1], *radius);
                    body.push_str(&format!("{} {} m ", n(x + r), n(y)));
                    for (c1, c2, end) in [([x + r, y + k], [x + k, y + r], [x, y + r]), ([x - k, y + r], [x - r, y + k], [x - r, y]), ([x - r, y - k], [x - k, y - r], [x, y - r]), ([x + k, y - r], [x + r, y - k], [x + r, y])] {
                        body.push_str(&format!("{} {} {} {} {} {} c ", n(c1[0]), n(c1[1]), n(c2[0]), n(c2[1]), n(end[0]), n(end[1])));
                    }
                    body.push_str("s\n");
                }
                Mark::Arc { center, radius, from, to, stroke } => {
                    set(&mut body, *stroke);
                    let points = arc_points(*center, *radius, *from, *to);
                    body.push_str(&format!("{} {} m ", n(points[0][0]), n(points[0][1])));
                    for p in &points[1..] {
                        body.push_str(&format!("{} {} l ", n(p[0]), n(p[1])));
                    }
                    body.push_str("S\n");
                }
                Mark::Arrow { tip, along } => {
                    let c = arrow_corners(*tip, *along);
                    body.push_str(&format!("{} {} m {} {} l {} {} l f\n", n(c[0][0]), n(c[0][1]), n(c[1][0]), n(c[1][1]), n(c[2][0]), n(c[2][1])));
                }
                Mark::Text { at, text, size, anchor } => {
                    let x = match anchor {
                        Anchor::Left => at[0],
                        Anchor::Middle => at[0] - text_width(text, *size) / 2.0,
                        Anchor::Right => at[0] - text_width(text, *size),
                    };
                    // The standard fonts speak Latin-1; anything else becomes a question mark.
                    let mut encoded = String::new();
                    for c in text.chars() {
                        match c {
                            '(' | ')' | '\\' => {
                                encoded.push('\\');
                                encoded.push(c);
                            }
                            c if (c as u32) < 128 => encoded.push(c),
                            c if (c as u32) < 256 => encoded.push_str(&format!("\\{:03o}", c as u32)),
                            _ => encoded.push('?'),
                        }
                    }
                    body.push_str(&format!("BT /F1 {:.2} Tf {} {} Td ({encoded}) Tj ET\n", size * PT * 1.35, n(x), n(at[1])));
                }
            }
        }
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Contents 5 0 R /Resources << /Font << /F1 4 0 R >> >> >>", n(self.width), n(self.height)),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
            format!("<< /Length {} >>\nstream\n{body}endstream", body.len()),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut starts = vec![];
        for (i, object) in objects.iter().enumerate() {
            starts.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", i + 1).as_bytes());
        }
        let table = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for start in starts {
            out.extend_from_slice(format!("{start:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n", objects.len() + 1).as_bytes());
        out
    }

    /// As a DXF file other CAD programs open: lines, circles, arcs and text on layers by kind of line.
    pub fn to_dxf(&self) -> String {
        let mut out = String::from("0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLTYPE\n70\n3\n");
        out.push_str("0\nLTYPE\n2\nCONTINUOUS\n70\n0\n3\nSolid\n72\n65\n73\n0\n40\n0.0\n");
        out.push_str("0\nLTYPE\n2\nHIDDEN\n70\n0\n3\nDashed\n72\n65\n73\n2\n40\n3.7\n49\n2.5\n49\n-1.2\n");
        out.push_str("0\nLTYPE\n2\nCENTER\n70\n0\n3\nCentre\n72\n65\n73\n4\n40\n12.5\n49\n8.0\n49\n-1.5\n49\n1.5\n49\n-1.5\n");
        out.push_str("0\nENDTAB\n0\nTABLE\n2\nLAYER\n70\n5\n");
        for (stroke, colour) in [(Stroke::Visible, 7), (Stroke::Hidden, 8), (Stroke::Thin, 3), (Stroke::Centre, 1), (Stroke::Frame, 7)] {
            let kind = match stroke {
                Stroke::Hidden => "HIDDEN",
                Stroke::Centre => "CENTER",
                _ => "CONTINUOUS",
            };
            out.push_str(&format!("0\nLAYER\n2\n{}\n70\n0\n62\n{colour}\n6\n{kind}\n", stroke.layer()));
        }
        out.push_str("0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n");
        let n = |v: f64| format!("{v:.4}");
        for mark in &self.marks {
            match mark {
                Mark::Line { a, b, stroke } => out.push_str(&format!("0\nLINE\n8\n{}\n10\n{}\n20\n{}\n11\n{}\n21\n{}\n", stroke.layer(), n(a[0]), n(a[1]), n(b[0]), n(b[1]))),
                Mark::Circle { center, radius, stroke } => out.push_str(&format!("0\nCIRCLE\n8\n{}\n10\n{}\n20\n{}\n40\n{}\n", stroke.layer(), n(center[0]), n(center[1]), n(*radius))),
                Mark::Arc { center, radius, from, to, stroke } => out.push_str(&format!("0\nARC\n8\n{}\n10\n{}\n20\n{}\n40\n{}\n50\n{}\n51\n{}\n", stroke.layer(), n(center[0]), n(center[1]), n(*radius), n(*from), n(*to))),
                Mark::Arrow { tip, along } => {
                    let c = arrow_corners(*tip, *along);
                    out.push_str(&format!("0\nSOLID\n8\nDIMENSIONS\n10\n{}\n20\n{}\n11\n{}\n21\n{}\n12\n{}\n22\n{}\n13\n{}\n23\n{}\n", n(c[0][0]), n(c[0][1]), n(c[1][0]), n(c[1][1]), n(c[2][0]), n(c[2][1]), n(c[2][0]), n(c[2][1])));
                }
                Mark::Text { at, text, size, anchor } => {
                    let x = match anchor {
                        Anchor::Left => at[0],
                        Anchor::Middle => at[0] - text_width(text, *size) / 2.0,
                        Anchor::Right => at[0] - text_width(text, *size),
                    };
                    // DXF writes the diameter sign and the degree sign its own way.
                    let text = text.replace('Ø', "%%c").replace('°', "%%d").replace('±', "%%p");
                    out.push_str(&format!("0\nTEXT\n8\nDIMENSIONS\n10\n{}\n20\n{}\n40\n{}\n1\n{text}\n", n(x), n(at[1]), n(*size)));
                }
            }
        }
        out.push_str("0\nENDSEC\n0\nEOF\n");
        out
    }

    /// As an SVG picture, in millimetres.
    pub fn to_svg(&self) -> String {
        let y = |v: f64| self.height - v;
        let mut out = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"0 0 {w} {h}\">\n<rect width=\"{w}\" height=\"{h}\" fill=\"white\"/>\n", w = self.width, h = self.height);
        let style = |stroke: Stroke| {
            let dashes = stroke.dashes();
            format!("fill=\"none\" stroke=\"black\" stroke-width=\"{}\" stroke-linecap=\"round\"{}", stroke.width(), if dashes.is_empty() { String::new() } else { format!(" stroke-dasharray=\"{}\"", dashes.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(" ")) })
        };
        for mark in &self.marks {
            match mark {
                Mark::Line { a, b, stroke } => out.push_str(&format!("<line x1=\"{:.3}\" y1=\"{:.3}\" x2=\"{:.3}\" y2=\"{:.3}\" {}/>\n", a[0], y(a[1]), b[0], y(b[1]), style(*stroke))),
                Mark::Circle { center, radius, stroke } => out.push_str(&format!("<circle cx=\"{:.3}\" cy=\"{:.3}\" r=\"{:.3}\" {}/>\n", center[0], y(center[1]), radius, style(*stroke))),
                Mark::Arc { center, radius, from, to, stroke } => {
                    let points: Vec<String> = arc_points(*center, *radius, *from, *to).iter().map(|p| format!("{:.3},{:.3}", p[0], y(p[1]))).collect();
                    out.push_str(&format!("<polyline points=\"{}\" {}/>\n", points.join(" "), style(*stroke)));
                }
                Mark::Arrow { tip, along } => {
                    let c = arrow_corners(*tip, *along);
                    out.push_str(&format!("<polygon points=\"{:.3},{:.3} {:.3},{:.3} {:.3},{:.3}\" fill=\"black\"/>\n", c[0][0], y(c[0][1]), c[1][0], y(c[1][1]), c[2][0], y(c[2][1])));
                }
                Mark::Text { at, text, size, anchor } => {
                    let anchor = match anchor {
                        Anchor::Left => "start",
                        Anchor::Middle => "middle",
                        Anchor::Right => "end",
                    };
                    let text = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                    out.push_str(&format!("<text x=\"{:.3}\" y=\"{:.3}\" font-family=\"Helvetica, Arial, sans-serif\" font-size=\"{:.3}\" text-anchor=\"{anchor}\">{text}</text>\n", at[0], y(at[1]), size * 1.35));
                }
            }
        }
        out.push_str("</svg>\n");
        out
    }

    /// Every mark as straight lines, text included, for drawing where there are no fonts: a picture for an agent.
    /// Each line is two points on the sheet and its width in mm.
    pub fn strokes(&self) -> Vec<(P2, P2, f64)> {
        let mut out = vec![];
        let dashed = |out: &mut Vec<(P2, P2, f64)>, a: P2, b: P2, stroke: Stroke| {
            let dashes = stroke.dashes();
            let length = gap(a, b);
            if dashes.is_empty() || length < 1e-9 {
                out.push((a, b, stroke.width()));
                return;
            }
            let at = |d: f64| [a[0] + (b[0] - a[0]) * d / length, a[1] + (b[1] - a[1]) * d / length];
            let (mut d, mut k) = (0.0, 0);
            while d < length {
                let end = (d + dashes[k % dashes.len()]).min(length);
                if k % 2 == 0 {
                    out.push((at(d), at(end), stroke.width()));
                }
                d = end;
                k += 1;
            }
        };
        for mark in &self.marks {
            match mark {
                Mark::Line { a, b, stroke } => dashed(&mut out, *a, *b, *stroke),
                Mark::Circle { center, radius, stroke } => {
                    for pair in arc_points(*center, *radius, 0.0, 360.0).windows(2) {
                        out.push((pair[0], pair[1], stroke.width()));
                    }
                }
                Mark::Arc { center, radius, from, to, stroke } => {
                    for pair in arc_points(*center, *radius, *from, *to).windows(2) {
                        out.push((pair[0], pair[1], stroke.width()));
                    }
                }
                Mark::Arrow { tip, along } => {
                    let c = arrow_corners(*tip, *along);
                    for (p, q) in [(c[0], c[1]), (c[1], c[2]), (c[2], c[0]), (c[0], [(c[1][0] + c[2][0]) / 2.0, (c[1][1] + c[2][1]) / 2.0])] {
                        out.push((p, q, 0.3));
                    }
                }
                Mark::Text { at, text, size, anchor } => {
                    let advance = size * 0.62;
                    let width = advance * text.chars().count() as f64;
                    let mut x = match anchor {
                        Anchor::Left => at[0],
                        Anchor::Middle => at[0] - width / 2.0,
                        Anchor::Right => at[0] - width,
                    };
                    for c in text.chars() {
                        for (p, q) in glyph(c) {
                            // Letters are drawn on a grid four wide and six tall.
                            let place = |g: (u8, u8)| [x + g.0 as f64 / 4.0 * advance * 0.8, at[1] + g.1 as f64 / 6.0 * size];
                            out.push((place(p), place(q), (size * 0.09).max(0.12)));
                        }
                        x += advance;
                    }
                }
            }
        }
        out
    }
}

/// A letter as a few straight lines on a grid four wide and six tall. Enough to read numbers and labels by.
fn glyph(c: char) -> Vec<((u8, u8), (u8, u8))> {
    let path = |points: &[(u8, u8)]| points.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>();
    let mut lines = match c.to_ascii_uppercase() {
        '0' | 'O' => path(&[(0, 0), (4, 0), (4, 6), (0, 6), (0, 0)]),
        '1' => path(&[(1, 5), (2, 6), (2, 0)]),
        '2' => path(&[(0, 6), (4, 6), (4, 3), (0, 3), (0, 0), (4, 0)]),
        '3' => [path(&[(0, 6), (4, 6), (4, 0), (0, 0)]), path(&[(1, 3), (4, 3)])].concat(),
        '4' => [path(&[(0, 6), (0, 3), (4, 3)]), path(&[(4, 6), (4, 0)])].concat(),
        '5' | 'S' => path(&[(4, 6), (0, 6), (0, 3), (4, 3), (4, 0), (0, 0)]),
        '6' => path(&[(4, 6), (0, 6), (0, 0), (4, 0), (4, 3), (0, 3)]),
        '7' => path(&[(0, 6), (4, 6), (2, 0)]),
        '8' | 'B' => [path(&[(0, 0), (4, 0), (4, 6), (0, 6), (0, 0)]), path(&[(0, 3), (4, 3)])].concat(),
        '9' => path(&[(0, 0), (4, 0), (4, 6), (0, 6), (0, 3), (4, 3)]),
        'A' => [path(&[(0, 0), (0, 4), (2, 6), (4, 4), (4, 0)]), path(&[(0, 3), (4, 3)])].concat(),
        'C' => path(&[(4, 6), (0, 6), (0, 0), (4, 0)]),
        'D' => path(&[(0, 0), (0, 6), (3, 6), (4, 5), (4, 1), (3, 0), (0, 0)]),
        'E' => [path(&[(4, 6), (0, 6), (0, 0), (4, 0)]), path(&[(0, 3), (3, 3)])].concat(),
        'F' => [path(&[(4, 6), (0, 6), (0, 0)]), path(&[(0, 3), (3, 3)])].concat(),
        'G' => path(&[(4, 6), (0, 6), (0, 0), (4, 0), (4, 3), (2, 3)]),
        'H' => [path(&[(0, 0), (0, 6)]), path(&[(4, 0), (4, 6)]), path(&[(0, 3), (4, 3)])].concat(),
        'I' => path(&[(2, 0), (2, 6)]),
        'J' => path(&[(4, 6), (4, 0), (0, 0), (0, 2)]),
        'K' => [path(&[(0, 0), (0, 6)]), path(&[(4, 6), (0, 3), (4, 0)])].concat(),
        'L' => path(&[(0, 6), (0, 0), (4, 0)]),
        'M' => path(&[(0, 0), (0, 6), (2, 3), (4, 6), (4, 0)]),
        'N' => path(&[(0, 0), (0, 6), (4, 0), (4, 6)]),
        'P' => path(&[(0, 0), (0, 6), (4, 6), (4, 3), (0, 3)]),
        'Q' => [path(&[(0, 0), (4, 0), (4, 6), (0, 6), (0, 0)]), path(&[(2, 2), (4, 0)])].concat(),
        'R' => [path(&[(0, 0), (0, 6), (4, 6), (4, 3), (0, 3)]), path(&[(1, 3), (4, 0)])].concat(),
        'T' => [path(&[(0, 6), (4, 6)]), path(&[(2, 6), (2, 0)])].concat(),
        'U' => path(&[(0, 6), (0, 0), (4, 0), (4, 6)]),
        'V' => path(&[(0, 6), (2, 0), (4, 6)]),
        'W' => path(&[(0, 6), (1, 0), (2, 3), (3, 0), (4, 6)]),
        'X' => [path(&[(0, 0), (4, 6)]), path(&[(0, 6), (4, 0)])].concat(),
        'Y' => [path(&[(0, 6), (2, 3), (4, 6)]), path(&[(2, 3), (2, 0)])].concat(),
        'Z' => path(&[(0, 6), (4, 6), (0, 0), (4, 0)]),
        'Ø' => [path(&[(0, 0), (4, 0), (4, 6), (0, 6), (0, 0)]), path(&[(0, 0), (4, 6)])].concat(),
        '.' | ',' => path(&[(2, 0), (2, 1)]),
        ':' => [path(&[(2, 1), (2, 2)]), path(&[(2, 4), (2, 5)])].concat(),
        '-' => path(&[(1, 3), (3, 3)]),
        '+' => [path(&[(0, 3), (4, 3)]), path(&[(2, 1), (2, 5)])].concat(),
        '/' => path(&[(0, 0), (4, 6)]),
        '°' => path(&[(1, 4), (3, 4), (3, 6), (1, 6), (1, 4)]),
        '(' => path(&[(3, 6), (2, 4), (2, 2), (3, 0)]),
        ')' => path(&[(1, 6), (2, 4), (2, 2), (1, 0)]),
        ' ' => vec![],
        _ => path(&[(1, 0), (3, 0), (3, 4), (1, 4), (1, 0)]),
    };
    lines.shrink_to_fit();
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box from the origin, with its twelve edges, as a kernel would mesh it.
    fn block(size: V3) -> RenderMesh {
        let corner = |i: usize| [if i & 1 == 0 { 0.0 } else { size[0] as f32 }, if i & 2 == 0 { 0.0 } else { size[1] as f32 }, if i & 4 == 0 { 0.0 } else { size[2] as f32 }];
        let mut mesh = RenderMesh { positions: vec![], normals: vec![], indices: vec![], triangle_faces: vec![], edges: vec![], edge_ids: vec![] };
        // Six faces, each two triangles with its own corners.
        for (face, (quad, normal)) in [([0, 2, 6, 4], [-1.0, 0.0, 0.0]), ([1, 5, 7, 3], [1.0, 0.0, 0.0]), ([0, 4, 5, 1], [0.0, -1.0, 0.0]), ([2, 3, 7, 6], [0.0, 1.0, 0.0]), ([0, 1, 3, 2], [0.0, 0.0, -1.0]), ([4, 6, 7, 5], [0.0, 0.0, 1.0])].into_iter().enumerate() {
            let base = mesh.positions.len() as u32;
            for i in quad {
                mesh.positions.push(corner(i));
                mesh.normals.push(normal);
            }
            mesh.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
            mesh.triangle_faces.extend([face as u32, face as u32]);
        }
        for (id, (a, b)) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)].into_iter().enumerate() {
            mesh.edges.extend([corner(a), corner(b)]);
            mesh.edge_ids.push(id as u32);
        }
        mesh
    }

    fn total(lines: &[[P2; 2]]) -> f64 {
        lines.iter().map(|l| gap(l[0], l[1])).sum()
    }

    #[test]
    fn a_block_is_seen_from_each_side_with_its_back_hidden() {
        let mesh = block([60.0, 40.0, 10.0]);
        // From the front: a 60 by 40 rectangle. The back edges lie under the front ones, and are not drawn twice.
        let front = project(&mesh, Look::Front, true, None);
        assert!((total(&front.visible) - 200.0).abs() < 1e-6, "{}", total(&front.visible));
        assert!(front.hidden.is_empty(), "{:?}", front.hidden);
        assert_eq!((front.low, front.high), ([0.0, 0.0], [60.0, 40.0]));
        assert_eq!(front.corners.len(), 4, "eight corners, in line two by two");
        // From above: 60 by 10, with the front of the block at the bottom.
        let top = project(&mesh, Look::Top, true, None);
        assert_eq!((top.low, top.high), ([0.0, -10.0], [60.0, 0.0]));
        assert!((total(&top.visible) - 140.0).abs() < 1e-6);
        // From the right, its depth runs across the paper.
        let right = project(&mesh, Look::Right, true, None);
        assert_eq!((right.high[0] - right.low[0], right.high[1] - right.low[1]), (10.0, 40.0));
        // In the isometric view three faces show: nine edges seen, three hidden behind them.
        let iso = project(&mesh, Look::Iso, true, None);
        let edges_3d = 4.0 * (60.0 + 40.0 + 10.0);
        let shrink = (2.0f64 / 3.0).sqrt();
        assert!((total(&iso.visible) - edges_3d * shrink * 0.75).abs() < 0.5, "{}", total(&iso.visible));
        assert!((total(&iso.hidden) - edges_3d * shrink * 0.25).abs() < 0.5, "{}", total(&iso.hidden));
        assert!(project(&mesh, Look::Iso, false, None).hidden.is_empty());
    }

    #[test]
    fn a_section_cuts_the_block_and_hatches_the_cut() {
        let mesh = block([60.0, 40.0, 10.0]);
        // Looking from the right, cut halfway along: the cut face is the block's 10 by 40 cross-section.
        let cut = project(&mesh, Look::Right, true, Some(30.0));
        assert!((total(&cut.cut) - 100.0).abs() < 1e-6, "{}", total(&cut.cut));
        assert!(!cut.hatch.is_empty());
        // Every hatch line lies within the cut face and runs at 45°.
        for l in &cut.hatch {
            for p in l {
                assert!(p[0] >= -10.0 - 1e-6 && p[0] <= 1e-6 && p[1] >= -1e-6 && p[1] <= 40.0 + 1e-6, "{p:?}");
            }
            assert!(((l[1][0] - l[0][0]).abs() - (l[1][1] - l[0][1]).abs()).abs() < 1e-6);
        }
        // Edges behind the cut face are not seen through it, though the model has no surface there: a rib inside the
        // block, further along than the cut, stays out of the seen lines.
        let mut ribbed = block([60.0, 40.0, 10.0]);
        let rib = block([10.0, 10.0, 6.0]);
        let base = ribbed.positions.len() as u32;
        let moved = |p: &[f32; 3]| [p[0] + 10.0, p[1] + 10.0, p[2] + 2.0];
        ribbed.positions.extend(rib.positions.iter().map(moved));
        ribbed.normals.extend(&rib.normals);
        ribbed.indices.extend(rib.indices.iter().map(|i| i + base));
        ribbed.triangle_faces.extend(rib.triangle_faces.iter().map(|f| f + 6));
        ribbed.edges.extend(rib.edges.iter().map(moved));
        ribbed.edge_ids.extend(rib.edge_ids.iter().map(|e| e + 12));
        let through = project(&ribbed, Look::Right, false, Some(30.0));
        let inside = |p: P2| p[0] < -0.5 && p[0] > -9.5 && p[1] > 0.5 && p[1] < 39.5;
        assert!(!through.visible.iter().any(|l| inside([(l[0][0] + l[1][0]) / 2.0, (l[0][1] + l[1][1]) / 2.0])), "{:?}", through.visible);
        // Nothing in front of the cut is left.
        assert!(cut.corners.iter().all(|(_, at)| at[0] <= 30.0 + 1e-6));
    }

    #[test]
    fn a_drawing_is_laid_out_and_written_out() {
        let mesh = block([60.0, 40.0, 10.0]);
        let mut drawing = Drawing { title: Title { title: "Base plate".into(), drawn_by: "N".into(), date: "2026-12-27".into(), ..Default::default() }, ..Default::default() };
        drawing.views.push(View { id: "front".into(), source: "plate.sprocky.json".into(), look: Look::Front, at: [120.0, 180.0], scale: 2.0, hidden: true, cut: None, exploded: 0.0, detail: None, broken: None, turn: 0.0 });
        drawing.views.push(View { id: "gone".into(), source: "missing.sprocky.json".into(), look: Look::Top, at: [300.0, 180.0], scale: 2.0, hidden: true, cut: None, exploded: 0.0, detail: None, broken: None, turn: 0.0 });
        // The plate's width along the bottom, measured in the model: 60, though it is drawn 120 mm wide.
        drawing.dimensions.push(Dimension { view: Some("front".into()), a: [0.0, 0.0, 10.0], b: [60.0, 0.0, 10.0], kind: DimKind::Horizontal, offset: -12.0, ..Default::default() });
        drawing.notes.push(Note { at: [20.0, 280.0], text: "Break all edges".into(), size: 3.5 });
        drawing.draft.push(Entity::Circle { center: [300.0, 100.0], radius: 15.0, pen: Pen::Thick });
        // A measurement on the sheet itself.
        drawing.dimensions.push(Dimension { view: None, a: [300.0, 100.0, 0.0], b: [315.0, 100.0, 0.0], kind: DimKind::Diameter, offset: 8.0, ..Default::default() });

        let mut shown = HashMap::new();
        shown.insert("front".to_string(), Shown { projection: project(&mesh, Look::Front, true, None), parts: vec![] });
        let page = layout(&drawing, &shown);
        assert_eq!((page.width, page.height), (420.0, 297.0));
        assert_eq!(page.problems.len(), 1, "{:?}", page.problems);
        // The view sits where it was put, at twice the size.
        assert_eq!(page.views[0], ("front".to_string(), [60.0, 140.0], [180.0, 220.0]));
        let texts: Vec<&str> = page.marks.iter().filter_map(|m| if let Mark::Text { text, .. } = m { Some(text.as_str()) } else { None }).collect();
        for expected in ["Base plate", "2:1", "60", "Ø30", "Break all edges", "Front", "missing.sprocky.json not found"] {
            assert!(texts.contains(&expected), "{expected} in {texts:?}");
        }
        // The dimension line is 12 mm below the plate's bottom edge.
        assert!(page.marks.iter().any(|m| matches!(m, Mark::Line { a, b, stroke: Stroke::Thin } if (a[1] - 128.0).abs() < 1e-9 && (b[1] - 128.0).abs() < 1e-9 && (b[0] - a[0]).abs() == 120.0)));

        // Written out three ways.
        let pdf = String::from_utf8_lossy(&page.to_pdf()).into_owned();
        assert!(pdf.starts_with("%PDF-1.4") && pdf.ends_with("%%EOF\n") && pdf.contains("/MediaBox [0 0 1190.551 841.890]") && pdf.contains("(Base plate) Tj") && pdf.contains("(\\33030) Tj"), "the diameter sign in the fonts' own code");
        let start: usize = pdf[pdf.rfind("startxref\n").unwrap() + 10..].lines().next().unwrap().parse().unwrap();
        assert!(pdf[start..].starts_with("xref"), "the table of contents is where the file says");
        let dxf = page.to_dxf();
        assert!(dxf.contains("0\nLINE\n8\nVISIBLE\n") && dxf.contains("0\nCIRCLE\n8\nVISIBLE\n10\n300.0000\n20\n100.0000\n40\n15.0000\n") && dxf.contains("%%c30") && dxf.ends_with("0\nEOF\n"));
        let svg = page.to_svg();
        assert!(svg.contains("viewBox=\"0 0 420 297\"") && svg.contains(">Base plate</text>") && svg.contains("stroke-dasharray"));
        assert!(page.strokes().len() > 100);

        // The file keeps what was asked for and nothing worked out.
        let text = serde_json::to_string(&drawing).unwrap();
        assert_eq!(serde_json::from_str::<Drawing>(&text).unwrap(), drawing);
        assert!(text.contains(r#""look":"front""#) && !text.contains("exploded") && !text.contains("balloons"));
        assert_eq!(serde_json::from_str::<Drawing>("{}").unwrap().sheet.size_mm(), [420.0, 297.0]);
    }

    #[test]
    fn a_detail_shows_one_corner_larger_and_is_marked_where_it_came_from() {
        let mut drawing = Drawing::default();
        drawing.views.push(View { id: "front".into(), source: "block".into(), look: Look::Front, at: [120.0, 180.0], scale: 1.0, hidden: true, cut: None, exploded: 0.0, detail: None, broken: None, turn: 0.0 });
        drawing.views.push(View { id: "corner".into(), source: "block".into(), look: Look::Front, at: [300.0, 180.0], scale: 4.0, hidden: true, cut: None, exploded: 0.0, detail: Some(Detail { at: [60.0, 40.0, 0.0], radius: 5.0 }), broken: None, turn: 0.0 });
        let projection = project(&block([60.0, 40.0, 10.0]), Look::Front, true, None);
        let shown: HashMap<String, Shown> = ["front", "corner"].iter().map(|id| (id.to_string(), Shown { projection: projection.clone(), parts: vec![] })).collect();
        let page = layout(&drawing, &shown);
        assert!(page.problems.is_empty(), "{:?}", page.problems);
        // The detail covers its circle, four times as large; the block's corner is at its middle.
        let detail = page.views.iter().find(|v| v.0 == "corner").unwrap();
        assert_eq!((detail.1, detail.2), ([280.0, 160.0], [320.0, 200.0]));
        assert_eq!(on_sheet(&drawing.views[1], &projection, [60.0, 40.0, 0.0]), [300.0, 180.0]);
        // Only the two edges that meet at the corner are in it, each 5 mm long, drawn 20 mm.
        let inside: Vec<f64> = page.marks.iter().filter_map(|m| if let Mark::Line { a, b, stroke: Stroke::Visible } = m { (a[0] > 250.0).then(|| gap(*a, *b)) } else { None }).collect();
        assert_eq!(inside.len(), 2, "{inside:?}");
        assert!(inside.iter().all(|l| (l - 20.0).abs() < 1e-6), "{inside:?}");
        // It is named with its scale, and circled and lettered on the view it came from.
        let texts: Vec<&str> = page.marks.iter().filter_map(|m| if let Mark::Text { text, .. } = m { Some(text.as_str()) } else { None }).collect();
        assert!(texts.contains(&"Detail A  (4:1)") && texts.contains(&"A"), "{texts:?}");
        assert!(page.marks.iter().any(|m| matches!(m, Mark::Circle { center, radius, .. } if *center == [150.0, 200.0] && *radius == 5.0)));
    }

    #[test]
    fn views_beside_a_view_look_from_the_right_side_for_the_projection_in_use() {
        // Third angle: what is to the right shows the right side, what is above shows the top.
        assert_eq!(Look::Front.beside([1.0, 0.0], false), Look::Right);
        assert_eq!(Look::Front.beside([0.0, 1.0], false), Look::Top);
        assert_eq!(Look::Front.beside([-1.0, 0.0], false), Look::Left);
        assert_eq!(Look::Front.beside([0.0, -1.0], false), Look::Bottom);
        // First angle: the other way round.
        assert_eq!(Look::Front.beside([1.0, 0.0], true), Look::Left);
        assert_eq!(Look::Front.beside([0.0, -1.0], true), Look::Top);
        // From a side view the neighbours are still named views; from the top view, the one beside it has no
        // name of its own, and keeps the top view's up so that the two line up.
        assert_eq!(Look::Right.beside([1.0, 0.0], false), Look::Back);
        let beside_top = Look::Top.beside([1.0, 0.0], false);
        assert!(matches!(beside_top, Look::Custom { .. }));
        assert_eq!(beside_top.basis().1, Look::Top.basis().1);
        assert_eq!(beside_top.basis().2, [1.0, 0.0, 0.0]);
    }

    #[test]
    fn a_broken_view_closes_up_on_the_paper_and_still_reads_the_full_size() {
        let mut drawing = Drawing::default();
        let whole = View { id: "front".into(), source: "bar".into(), look: Look::Front, at: [200.0, 150.0], scale: 1.0, hidden: false, cut: None, exploded: 0.0, detail: None, broken: None, turn: 0.0 };
        drawing.views.push(View { broken: Some(Break { across: true, from: 20.0, to: 180.0 }), ..whole.clone() });
        drawing.dimensions.push(Dimension { view: Some("front".into()), a: [0.0, 0.0, 0.0], b: [200.0, 0.0, 0.0], kind: DimKind::Horizontal, offset: -10.0, ..Default::default() });
        let projection = project(&block([200.0, 20.0, 10.0]), Look::Front, false, None);
        let shown: HashMap<String, Shown> = [("front".to_string(), Shown { projection: projection.clone(), parts: vec![] })].into();
        let page = layout(&drawing, &shown);
        // 200 mm with 160 left out and a 4 mm gap in their place.
        let view = &page.views[0];
        assert!((view.2[0] - view.1[0] - 44.0).abs() < 1e-9, "{view:?}");
        let texts: Vec<&str> = page.marks.iter().filter_map(|m| if let Mark::Text { text, .. } = m { Some(text.as_str()) } else { None }).collect();
        assert!(texts.contains(&"200"), "{texts:?}");
        // Nothing of the long edges is drawn in the stretch that was left out, and a place on the paper maps back
        // to the point of the part that is drawn there.
        let v = &drawing.views[0];
        let longest = page.marks.iter().filter_map(|m| if let Mark::Line { a, b, stroke: Stroke::Visible } = m { Some(gap(*a, *b)) } else { None }).fold(0.0, f64::max);
        assert!(longest <= 20.0 + 1e-9, "{longest}");
        for q in [[5.0, 3.0], [190.0, 12.0]] {
            let back = v.unplace(&projection, v.place(&projection, q));
            assert!(gap(back, q) < 1e-9, "{q:?} came back as {back:?}");
        }
    }

    #[test]
    fn an_angle_and_a_tolerance_are_written_out() {
        let mut drawing = Drawing::default();
        drawing.dimensions.push(Dimension { a: [100.0, 100.0, 0.0], b: [140.0, 100.0, 0.0], c: Some([100.0, 130.0, 0.0]), kind: DimKind::Angle, offset: 20.0, ..Default::default() });
        drawing.dimensions.push(Dimension { a: [100.0, 50.0, 0.0], b: [130.0, 50.0, 0.0], kind: DimKind::Horizontal, plus: 0.1, minus: 0.1, prefix: "2×".into(), ..Default::default() });
        drawing.dimensions.push(Dimension { a: [200.0, 50.0, 0.0], b: [204.0, 50.0, 0.0], kind: DimKind::Diameter, plus: 0.2, fit: "H7".into(), ..Default::default() });
        let page = layout(&drawing, &HashMap::new());
        let texts: Vec<&str> = page.marks.iter().filter_map(|m| if let Mark::Text { text, .. } = m { Some(text.as_str()) } else { None }).collect();
        for wanted in ["90°", "2× 30 ±0.1", "Ø8 +0.2/-0 H7"] {
            assert!(texts.contains(&wanted), "{wanted} in {texts:?}");
        }
        // The arc runs the short way, from the first side to the second.
        assert!(page.marks.iter().any(|m| matches!(m, Mark::Arc { center, radius, from, to, .. } if *center == [100.0, 100.0] && *radius == 20.0 && from.abs() < 1e-9 && (*to - 90.0).abs() < 1e-9)));
        assert_eq!(angle_span([0.0, 0.0], [0.0, 1.0], [1.0, 0.0]), (0.0, 90.0));
    }

    #[test]
    fn what_is_drawn_keeps_its_relations_when_it_is_dragged() {
        let line = |a: P2, b: P2| Entity::Line { a, b, pen: Pen::Thick };
        let at = |entity: usize, spot: Spot| At { entity, spot };
        // A rectangle: four lines joined at the corners, two level and two upright.
        let mut drawing = Drawing { draft: vec![line([0.0, 0.0], [40.0, 0.0]), line([40.0, 0.0], [40.0, 20.0]), line([40.0, 20.0], [0.0, 20.0]), line([0.0, 20.0], [0.0, 0.0])], ..Default::default() };
        for k in 0..4 {
            drawing.relations.push(Relation::Coincident { a: at(k, Spot::B), b: at((k + 1) % 4, Spot::A) });
            drawing.relations.push(if k % 2 == 0 { Relation::Horizontal { line: k } } else { Relation::Vertical { line: k } });
        }
        // Its top right corner is pulled out: it is still a rectangle, now 55 by 30, and the far corner has not moved.
        drawing.settle(Some((at(1, Spot::B), [55.0, 30.0]))).unwrap();
        let ends: Vec<(P2, P2)> = drawing.draft.iter().map(|e| if let Entity::Line { a, b, .. } = e { (*a, *b) } else { unreachable!() }).collect();
        let close = |p: P2, q: P2| gap(p, q) < 1e-6;
        assert!(close(ends[1].1, [55.0, 30.0]) && close(ends[0].0, [0.0, 0.0]), "{ends:?}");
        assert!(close(ends[0].1, [55.0, 0.0]) && close(ends[2].1, [0.0, 30.0]), "{ends:?}");
        for k in 0..4 {
            assert!(close(ends[k].1, ends[(k + 1) % 4].0), "corner {k} came apart: {ends:?}");
        }
        // A circle kept tangent to the bottom line and at a set size follows when its middle is dragged sideways.
        drawing.draft.push(Entity::Circle { center: [20.0, 8.0], radius: 8.0, pen: Pen::Thick });
        drawing.relations.push(Relation::Tangent { line: 0, circle: 4 });
        drawing.relations.push(Relation::Diameter { circle: 4, value: 16.0 });
        drawing.relations.push(Relation::Fixed { point: at(0, Spot::A) });
        drawing.settle(Some((at(4, Spot::Centre), [35.0, 11.0]))).unwrap();
        let Entity::Circle { center, radius, .. } = drawing.draft[4] else { unreachable!() };
        assert!((radius - 8.0).abs() < 1e-6 && (center[1] - 8.0).abs() < 1e-4 && (center[0] - 35.0).abs() < 0.5, "{center:?} {radius}");
        // Asking for a level line to be upright as well, at a kept length, cannot be: nothing is changed.
        let before = drawing.clone();
        drawing.relations.push(Relation::Length { line: 0, value: 55.0 });
        drawing.relations.push(Relation::Vertical { line: 0 });
        assert!(drawing.settle(None).is_err());
        assert_eq!(drawing.draft, before.draft);
        // Taking a thing away lets go of what was about it and renumbers the rest.
        let mut drawing = before;
        drawing.draft.remove(1);
        drawing.draft_replaced(1, 0);
        assert!(drawing.relations.iter().all(|r| r.entities().iter().all(|e| *e < drawing.draft.len())));
        assert!(drawing.relations.contains(&Relation::Tangent { line: 0, circle: 3 }) && drawing.relations.contains(&Relation::Vertical { line: 2 }), "{:?}", drawing.relations);
        drawing.settle(None).unwrap();
    }

    #[test]
    fn a_turned_view_is_laid_out_turned_and_maps_back() {
        let projection = project(&block([60.0, 40.0, 10.0]), Look::Front, false, None);
        let view = View { id: "front".into(), source: "block".into(), look: Look::Front, at: [200.0, 150.0], scale: 2.0, hidden: false, cut: None, exploded: 0.0, detail: None, broken: None, turn: 90.0 };
        // A quarter turn anticlockwise: the block's right end points up the sheet.
        let corner = on_sheet(&view, &projection, [60.0, 0.0, 10.0]);
        assert!(gap(corner, [240.0, 210.0]) < 1e-9, "{corner:?}");
        for q in [[3.0, 4.0], [60.0, 40.0]] {
            assert!(gap(view.unplace(&projection, view.place(&projection, q)), q) < 1e-9);
        }
        let drawing = Drawing { views: vec![view], ..Default::default() };
        let page = layout(&drawing, &[("front".to_string(), Shown { projection, parts: vec![] })].into());
        // It covers 80 across and 120 up, where unturned it would cover 120 by 80.
        let covers = &page.views[0];
        assert!(gap(covers.1, [160.0, 90.0]) < 1e-9 && gap(covers.2, [240.0, 210.0]) < 1e-9, "{covers:?}");
    }

    #[test]
    fn an_assembly_gets_a_parts_list_and_numbered_balloons() {
        let mut drawing = Drawing::default();
        drawing.views.push(View { id: "iso".into(), source: "gearbox.assembly.json".into(), look: Look::Iso, at: [150.0, 170.0], scale: 1.0, hidden: false, cut: None, exploded: 1.0, detail: None, broken: None, turn: 0.0 });
        drawing.parts_list = Some([410.0, 287.0]);
        drawing.balloons.push(Balloon { view: "iso".into(), part: 2, at: [60.0, 240.0] });
        let mut shown = HashMap::new();
        shown.insert("iso".to_string(), Shown { projection: project(&block([60.0, 40.0, 10.0]), Look::Iso, false, None), parts: vec![("housing".into(), [0.0, 0.0]), ("pin".into(), [10.0, 5.0]), ("pin 2".into(), [20.0, 5.0]), ("disc".into(), [5.0, 9.0])] });
        let page = layout(&drawing, &shown);
        let texts: Vec<(&str, P2)> = page.marks.iter().filter_map(|m| if let Mark::Text { text, at, .. } = m { Some((text.as_str(), *at)) } else { None }).collect();
        let has = |t: &str| texts.iter().any(|(text, _)| *text == t);
        // Two pins are one row with a count of two.
        assert!(has("ITEM") && has("housing") && has("pin") && has("disc") && !has("pin 2"));
        let pin_row = texts.iter().find(|(t, _)| *t == "pin").unwrap().1[1];
        assert!(texts.iter().any(|(t, at)| *t == "2" && (at[1] - pin_row).abs() < 1e-9 && at[0] > 400.0), "quantity 2 on the pin's row");
        // The balloon on the second pin carries the pin's item number.
        assert!(texts.iter().any(|(t, at)| *t == "2" && (at[0] - 60.0).abs() < 1e-9));
        assert!(page.marks.iter().any(|m| matches!(m, Mark::Circle { center, radius, .. } if *center == [60.0, 240.0] && *radius == 4.0)));
        assert!(page.problems.is_empty());
        assert_eq!((scale_text(0.5), scale_text(2.0), scale_text(1.0)), ("1:2".into(), "2:1".into(), "1:1".into()));
    }
}
