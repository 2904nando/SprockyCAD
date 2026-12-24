//! Sketch mode: drawing, selecting, constraining and dimensioning on a plane.
//!
//! The session owns a working copy of the sketch. Nothing reaches the model
//! until the sketch is finished, so cancelling is always safe.

use crate::theme;
use crate::viewport::Camera;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Response, Stroke};
use glam::Vec3;
use sprocky_core::sketch::{self, Constraint, ConstraintKind as K, Curve, CurveKind, Id, Point, SketchGeometry, SolveReport, Status, ORIGIN};
use sprocky_core::{Frame, Plane};

type V2 = [f64; 2];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Line,
    Rectangle,
    Circle,
    Dimension,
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
    Fix,
}

pub struct DimEdit {
    pub constraint: Id,
    pub text: String,
    is_new: bool,
    needs_focus: bool,
}

#[derive(Clone, Copy)]
struct Anchor {
    id: Option<Id>,
    at: V2,
}

struct Drag {
    point: Id,
    before: SketchGeometry,
    moved: bool,
}

pub struct SketchSession {
    /// The feature being edited, or `None` for a new sketch.
    pub feature_id: Option<String>,
    pub plane: Plane,
    pub frame: Frame,
    pub geo: SketchGeometry,
    pub report: SolveReport,
    pub tool: Tool,
    pub selection: Vec<Pick>,
    pub dim_edit: Option<DimEdit>,
    /// Something went wrong that the user should hear about; the app shows and clears it.
    pub message: Option<String>,
    anchor: Option<Anchor>,
    chain_start: Option<Id>,
    drag: Option<Drag>,
    dim_pick: Option<Id>,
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

/// Show a length without noise: up to three decimals, no trailing zeros.
pub fn format_value(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" {
        "0".into()
    } else {
        s.into()
    }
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
        K::Radius { circle, .. } | K::Diameter { circle, .. } => (vec![], vec![*circle]),
    }
}

fn curve_points(kind: &CurveKind) -> Vec<Id> {
    match kind {
        CurveKind::Line { a, b } => vec![*a, *b],
        CurveKind::Circle { center, .. } => vec![*center],
        CurveKind::Arc { center, start, end } => vec![*center, *start, *end],
    }
}

/// Drop constraints that lost what they referred to, and points nothing uses.
fn tidy(g: &mut SketchGeometry) {
    let used: Vec<Id> = g.curves.iter().flat_map(|c| curve_points(&c.kind)).collect();
    g.points.retain(|p| used.contains(&p.id));
    let points: Vec<Id> = g.points.iter().map(|p| p.id).chain([ORIGIN]).collect();
    let curves: Vec<Id> = g.curves.iter().map(|c| c.id).collect();
    g.constraints.retain(|c| {
        let (p, cv) = refs(&c.kind);
        p.iter().all(|id| points.contains(id)) && cv.iter().all(|id| curves.contains(id))
    });
}

fn new_point(g: &mut SketchGeometry, at: V2) -> Id {
    let id = g.next_point_id();
    g.points.push(Point { id, at });
    id
}
fn new_curve(g: &mut SketchGeometry, kind: CurveKind) -> Id {
    let id = g.next_curve_id();
    g.curves.push(Curve { id, construction: false, kind });
    id
}
fn new_constraint(g: &mut SketchGeometry, kind: K) -> Id {
    let id = g.next_constraint_id();
    g.constraints.push(Constraint { id, kind });
    id
}

impl SketchSession {
    pub fn new(feature_id: Option<String>, plane: Plane, geo: SketchGeometry) -> Result<Self, String> {
        let frame = plane.frame().map_err(|e| e.message)?;
        geo.validate()?;
        let mut session = Self {
            feature_id,
            plane,
            frame,
            geo,
            report: SolveReport { status: Status::UnderDefined, dof: 0, redundant: 0, free_points: vec![], free_circles: vec![] },
            tool: Tool::Line,
            selection: vec![],
            dim_edit: None,
            message: None,
            anchor: None,
            chain_start: None,
            drag: None,
            dim_pick: None,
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
        let pts: Vec<V2> = self.geo.points.iter().map(|p| p.at).chain([[0.0, 0.0]]).collect();
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for p in &pts {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        for c in &self.geo.curves {
            if let CurveKind::Circle { center, radius } = c.kind {
                if let Some(ctr) = self.geo.point(center) {
                    for k in 0..2 {
                        lo[k] = lo[k].min(ctr[k] - radius);
                        hi[k] = hi[k].max(ctr[k] + radius);
                    }
                }
            }
        }
        let center = self.to_world([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0]);
        let radius = (length(sub(hi, lo)) / 2.0).max(40.0);
        (center, radius as f32)
    }

    pub fn status_text(&self) -> (String, Color32) {
        match self.report.status {
            _ if self.is_empty() => ("Empty sketch".into(), theme::MUTED),
            Status::FullyDefined => ("Fully defined".into(), theme::GOOD),
            Status::UnderDefined => (format!("Under defined · {} free", self.report.dof), theme::ACCENT),
            Status::OverDefined => ("Over defined".into(), theme::BAD),
        }
    }

    pub fn hint(&self) -> &'static str {
        if self.dim_edit.is_some() {
            return "Type a value, then press Enter. Esc cancels.";
        }
        match (self.tool, self.anchor.is_some()) {
            (Tool::Select, _) => "Click to select, drag a point to move it. Shift-click adds to the selection.",
            (Tool::Line, false) => "Click to start a line.",
            (Tool::Line, true) => "Click the next point. Double-click or Esc ends the chain.",
            (Tool::Rectangle, false) => "Click the first corner.",
            (Tool::Rectangle, true) => "Click the opposite corner.",
            (Tool::Circle, false) => "Click the centre.",
            (Tool::Circle, true) => "Click to set the radius.",
            (Tool::Dimension, _) if self.dim_pick.is_some() => "Click a second point, or a line to measure from.",
            (Tool::Dimension, _) => "Click a line or circle to dimension it, or a point to start a distance.",
        }
    }

    pub fn set_tool(&mut self, tool: Tool) {
        self.tool = tool;
        self.anchor = None;
        self.chain_start = None;
        self.dim_pick = None;
        self.cancel_dim_edit();
        if tool != Tool::Select {
            self.selection.clear();
        }
    }

    /// Esc: back out one step. Returns false when there was nothing left to back out of.
    pub fn escape(&mut self) -> bool {
        if self.dim_edit.is_some() {
            self.cancel_dim_edit();
        } else if self.anchor.is_some() || self.dim_pick.is_some() {
            self.anchor = None;
            self.chain_start = None;
            self.dim_pick = None;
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
        if self.geo.validate().is_err() {
            self.geo = before;
            self.resolve();
            return false;
        }
        self.resolve();
        if self.report.status == Status::OverDefined {
            self.geo = before;
            self.resolve();
            self.message = Some(problem.into());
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
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn undo(&mut self) {
        if let Some(g) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.geo, g));
            self.after_history();
        }
    }
    pub fn redo(&mut self) {
        if let Some(g) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.geo, g));
            self.after_history();
        }
    }
    fn after_history(&mut self) {
        self.anchor = None;
        self.chain_start = None;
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
                Pick::Point(id) => self.geo.curves.retain(|c| !curve_points(&c.kind).contains(&id)),
            }
        }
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
                    Some(_) => rounds.push(*id),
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
            Relation::Equal if n == (2, 0, 0) => vec![K::EqualLength { a: l[0], b: l[1] }],
            Relation::Equal if n == (0, 2, 0) => vec![K::EqualRadius { a: r[0], b: r[1] }],
            Relation::Tangent if n == (1, 1, 0) => vec![K::Tangent { line: l[0], circle: r[0] }],
            Relation::Midpoint if n == (1, 0, 1) => vec![K::Midpoint { point: p[0], line: l[0] }],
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
}

/// A curve as a polyline in sketch coordinates.
pub fn curve_outline(g: &SketchGeometry, kind: &CurveKind) -> Vec<V2> {
    {
        match kind {
            CurveKind::Line { a, b } => g.point(*a).zip(g.point(*b)).map(|(a, b)| vec![a, b]).unwrap_or_default(),
            CurveKind::Circle { center, radius } => g.point(*center).map(|c| (0..=72).map(|k| (k as f64 / 72.0 * std::f64::consts::TAU).sin_cos()).map(|(s, co)| [c[0] + radius * co, c[1] + radius * s]).collect()).unwrap_or_default(),
            CurveKind::Arc { center, start, end } => {
                let (Some(c), Some(s), Some(e)) = (g.point(*center), g.point(*start), g.point(*end)) else { return vec![] };
                let a0 = (s[1] - c[1]).atan2(s[0] - c[0]);
                let mut a1 = (e[1] - c[1]).atan2(e[0] - c[0]);
                if a1 <= a0 {
                    a1 += std::f64::consts::TAU;
                }
                let r = length(sub(s, c));
                (0..=48).map(|k| a0 + (a1 - a0) * k as f64 / 48.0).map(|a| [c[0] + r * a.cos(), c[1] + r * a.sin()]).collect()
            }
        }
    }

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

    /// Where a click lands for a drawing tool: an existing point if one is close,
    /// otherwise the cursor, pulled level or upright with the anchor when nearly so.
    fn snap(&self, pos: Pos2, camera: &Camera, rect: Rect) -> Option<(Option<Id>, V2, Option<Relation>)> {
        for (id, at) in self.geo.points.iter().map(|p| (p.id, p.at)).chain([(ORIGIN, [0.0, 0.0])]) {
            if self.to_screen(at, camera, rect).is_some_and(|s| s.distance(pos) < 9.0) {
                return Some((Some(id), at, None));
            }
        }
        let mut at = self.from_screen(pos, camera, rect)?;
        let mut inferred = None;
        if let (Tool::Line, Some(anchor)) = (self.tool, self.anchor) {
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
        Some((None, at, inferred))
    }

    // --- interaction ---------------------------------------------------------

    fn place(&mut self, pos: Pos2, camera: &Camera, rect: Rect) {
        let Some((snap_id, at, inferred)) = self.snap(pos, camera, rect) else { return };
        let Some(anchor) = self.anchor else {
            self.anchor = Some(Anchor { id: snap_id, at });
            return;
        };
        let too_close = self.to_screen(anchor.at, camera, rect).is_some_and(|a| a.distance(pos) < 3.0);
        let before = self.geo.clone();
        match self.tool {
            Tool::Line => {
                if too_close || snap_id.is_some() && snap_id == anchor.id {
                    self.anchor = None;
                    self.chain_start = None;
                    return;
                }
                let a = anchor.id.unwrap_or_else(|| new_point(&mut self.geo, anchor.at));
                let b = snap_id.unwrap_or_else(|| new_point(&mut self.geo, at));
                let line = new_curve(&mut self.geo, CurveKind::Line { a, b });
                match inferred {
                    Some(Relation::Horizontal) => drop(new_constraint(&mut self.geo, K::Horizontal { line })),
                    Some(Relation::Vertical) => drop(new_constraint(&mut self.geo, K::Vertical { line })),
                    _ => {}
                }
                if self.commit(before, "") {
                    let closed = self.chain_start == Some(b);
                    self.chain_start = self.chain_start.or(Some(a));
                    self.anchor = if closed { None } else { self.geo.point(b).map(|at| Anchor { id: Some(b), at }) };
                    if closed {
                        self.chain_start = None;
                    }
                }
            }
            Tool::Rectangle => {
                if (at[0] - anchor.at[0]).abs() < 1e-6 || (at[1] - anchor.at[1]).abs() < 1e-6 || too_close {
                    return;
                }
                let g = &mut self.geo;
                let p1 = anchor.id.unwrap_or_else(|| new_point(g, anchor.at));
                let p2 = new_point(g, [at[0], anchor.at[1]]);
                let p3 = snap_id.unwrap_or_else(|| new_point(g, at));
                let p4 = new_point(g, [anchor.at[0], at[1]]);
                for (i, (a, b)) in [(p1, p2), (p2, p3), (p3, p4), (p4, p1)].into_iter().enumerate() {
                    let line = new_curve(g, CurveKind::Line { a, b });
                    new_constraint(g, if i % 2 == 0 { K::Horizontal { line } } else { K::Vertical { line } });
                }
                self.commit(before, "");
                self.anchor = None;
            }
            Tool::Circle => {
                let radius = length(sub(at, anchor.at));
                if radius < 1e-6 || too_close {
                    return;
                }
                let center = anchor.id.unwrap_or_else(|| new_point(&mut self.geo, anchor.at));
                new_curve(&mut self.geo, CurveKind::Circle { center, radius });
                self.commit(before, "");
                self.anchor = None;
            }
            Tool::Select | Tool::Dimension => {}
        }
    }

    fn add_dimension(&mut self, kind: K) {
        let before = self.geo.clone();
        let redundant = self.report.redundant;
        let id = new_constraint(&mut self.geo, kind);
        self.dim_pick = None;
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

    fn dimension_click(&mut self, pick: Option<Pick>) {
        let g = &self.geo;
        match pick {
            Some(Pick::Curve(id)) => match (g.curve(id).map(|c| c.kind.clone()), self.dim_pick) {
                (Some(CurveKind::Line { .. }), Some(point)) => {
                    let value = point_line_distance(g, point, id).unwrap_or(0.0);
                    self.add_dimension(K::PointLineDistance { point, line: id, value });
                }
                (Some(CurveKind::Line { a, b }), None) => {
                    let value = g.point(a).zip(g.point(b)).map(|(a, b)| length(sub(a, b))).unwrap_or(0.0);
                    self.add_dimension(K::Distance { a, b, value });
                }
                (Some(CurveKind::Circle { radius, .. }), _) => self.add_dimension(K::Diameter { circle: id, value: radius * 2.0 }),
                (Some(CurveKind::Arc { .. }), _) => {
                    let value = g.radius(id).unwrap_or(1.0);
                    self.add_dimension(K::Radius { circle: id, value });
                }
                (None, _) => {}
            },
            Some(Pick::Point(id)) => match self.dim_pick {
                Some(first) if first != id => {
                    let value = g.point(first).zip(g.point(id)).map(|(a, b)| length(sub(a, b))).unwrap_or(0.0);
                    self.add_dimension(K::Distance { a: first, b: id, value });
                }
                _ => self.dim_pick = Some(id),
            },
            Some(Pick::Constraint(id)) => self.edit_dimension(id),
            None => self.dim_pick = None,
        }
    }

    fn edit_dimension(&mut self, id: Id) {
        if let Some(value) = self.geo.constraints.iter().find(|c| c.id == id).and_then(|c| c.kind.value()) {
            self.dim_edit = Some(DimEdit { constraint: id, text: format_value(value), is_new: false, needs_focus: true });
        }
    }

    fn apply_dim_edit(&mut self) {
        let Some(edit) = self.dim_edit.take() else { return };
        let parsed = edit.text.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0);
        let Some(value) = parsed else {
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

    /// Handle input and draw the sketch over the viewport.
    pub fn ui(&mut self, ui: &mut egui::Ui, rect: Rect, response: &Response, camera: &Camera) {
        let pointer = response.hover_pos();
        let hovered = pointer.and_then(|p| self.hit_test(p, camera, rect));
        let shift = ui.input(|i| i.modifiers.shift);

        if self.dim_edit.is_none() {
            match self.tool {
                Tool::Select => {
                    if response.drag_started_by(egui::PointerButton::Primary) {
                        let origin = ui.input(|i| i.pointer.press_origin());
                        if let Some(Pick::Point(id)) = origin.and_then(|p| self.hit_test(p, camera, rect)).filter(|p| *p != Pick::Point(ORIGIN)) {
                            self.drag = Some(Drag { point: id, before: self.geo.clone(), moved: false });
                        }
                    }
                    if let (Some(point), Some(pos)) = (self.drag.as_ref().map(|d| d.point), pointer) {
                        if response.dragged_by(egui::PointerButton::Primary) {
                            if let Some(target) = self.from_screen(pos, camera, rect) {
                                let mut trial = self.geo.clone();
                                let report = sketch::solve(&mut trial, Some((point, target)));
                                if report.status != Status::OverDefined {
                                    self.geo = trial;
                                    self.report = report;
                                    if let Some(drag) = &mut self.drag {
                                        drag.moved = true;
                                    }
                                }
                            }
                        }
                    }
                    if response.drag_stopped() {
                        if let Some(drag) = self.drag.take() {
                            if drag.moved {
                                self.resolve();
                                self.undo.push(drag.before);
                                self.redo.clear();
                            }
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
                Tool::Line | Tool::Rectangle | Tool::Circle => {
                    if response.double_clicked() && self.tool == Tool::Line {
                        self.anchor = None;
                        self.chain_start = None;
                    } else if response.clicked() {
                        if let Some(pos) = pointer {
                            self.place(pos, camera, rect);
                        }
                    }
                    if response.secondary_clicked() {
                        self.anchor = None;
                        self.chain_start = None;
                    }
                }
                Tool::Dimension => {
                    if response.clicked() {
                        self.dimension_click(hovered);
                    }
                }
            }
        }

        self.labels = self.draw(ui, rect, camera, pointer, hovered);
    }

    /// Draws the sketch and returns where each dimension and relation label ended up, for clicking.
    fn draw(&self, ui: &mut egui::Ui, rect: Rect, camera: &Camera, pointer: Option<Pos2>, hovered: Option<Pick>) -> Vec<(Id, Rect)> {
        let painter = ui.painter_at(rect);
        let upp = camera.units_per_point(rect) as f64;
        let screen = |p: V2| self.to_screen(p, camera, rect);

        // Grid: a spacing that lands near 48 points on screen, from the 1-2-5 series.
        let raw = upp * 48.0;
        let decade = 10f64.powf(raw.log10().floor());
        let step = [1.0, 2.0, 5.0, 10.0].into_iter().map(|m| m * decade).find(|s| *s >= raw).unwrap_or(decade * 10.0);
        let corners: Vec<V2> = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()].into_iter().filter_map(|c| self.from_screen(c, camera, rect)).collect();
        if corners.len() == 4 {
            let lo = [corners.iter().map(|c| c[0]).fold(f64::INFINITY, f64::min), corners.iter().map(|c| c[1]).fold(f64::INFINITY, f64::min)];
            let hi = [corners.iter().map(|c| c[0]).fold(f64::NEG_INFINITY, f64::max), corners.iter().map(|c| c[1]).fold(f64::NEG_INFINITY, f64::max)];
            if (hi[0] - lo[0]) / step < 240.0 && (hi[1] - lo[1]) / step < 240.0 {
                let grid = Stroke::new(1.0, Color32::from_white_alpha(9));
                let major = Stroke::new(1.0, Color32::from_white_alpha(20));
                let mut k = (lo[0] / step).floor() as i64;
                while (k as f64) * step <= hi[0] {
                    let x = k as f64 * step;
                    if let (Some(a), Some(b)) = (screen([x, lo[1]]), screen([x, hi[1]])) {
                        painter.line_segment([a, b], if k == 0 { Stroke::new(1.0, theme::AXIS_Y.gamma_multiply(0.55)) } else if k % 5 == 0 { major } else { grid });
                    }
                    k += 1;
                }
                let mut k = (lo[1] / step).floor() as i64;
                while (k as f64) * step <= hi[1] {
                    let y = k as f64 * step;
                    if let (Some(a), Some(b)) = (screen([lo[0], y]), screen([hi[0], y])) {
                        painter.line_segment([a, b], if k == 0 { Stroke::new(1.0, theme::AXIS_X.gamma_multiply(0.55)) } else if k % 5 == 0 { major } else { grid });
                    }
                    k += 1;
                }
            }
        }

        // Curves: blue can still move, white is pinned down, amber is selected.
        for curve in &self.geo.curves {
            let pick = Pick::Curve(curve.id);
            let selected = self.selection.contains(&pick);
            let color = if selected {
                theme::SELECT
            } else if curve.construction {
                theme::MUTED
            } else if self.curve_is_free(curve) {
                theme::ACCENT
            } else {
                theme::TEXT
            };
            let width = if selected || hovered == Some(pick) { 2.6 } else { 1.8 };
            let points: Vec<Pos2> = self.outline(&curve.kind).iter().filter_map(|p| screen(*p)).collect();
            if curve.construction {
                painter.extend(egui::Shape::dashed_line(&points, Stroke::new(1.3, color), 6.0, 4.0));
            } else {
                painter.line(points, Stroke::new(width, color));
            }
        }

        // Points.
        for point in &self.geo.points {
            let Some(s) = screen(point.at) else { continue };
            let pick = Pick::Point(point.id);
            let selected = self.selection.contains(&pick) || self.dim_pick == Some(point.id);
            let free = self.report.free_points.contains(&point.id);
            let color = if selected { theme::SELECT } else if free { theme::ACCENT } else { theme::TEXT };
            let radius = if selected || hovered == Some(pick) { 4.8 } else { 3.2 };
            painter.circle_filled(s, radius, color);
            painter.circle_stroke(s, radius, Stroke::new(1.0, theme::VIEWPORT));
        }
        if let Some(o) = screen([0.0, 0.0]) {
            let highlighted = hovered == Some(Pick::Point(ORIGIN)) || self.selection.contains(&Pick::Point(ORIGIN)) || self.dim_pick == Some(ORIGIN);
            let color = if highlighted { theme::SELECT } else { theme::MUTED };
            painter.circle_stroke(o, 5.0, Stroke::new(1.5, color));
            painter.line_segment([o - egui::vec2(8.0, 0.0), o + egui::vec2(8.0, 0.0)], Stroke::new(1.0, color));
            painter.line_segment([o - egui::vec2(0.0, 8.0), o + egui::vec2(0.0, 8.0)], Stroke::new(1.0, color));
        }

        // Relations (small badges) and dimensions (value pills).
        let mut stacked: std::collections::HashMap<(i32, i32), f32> = std::collections::HashMap::new();
        let mut labels = Vec::new();
        let editing = self.dim_edit.as_ref().map(|e| e.constraint);
        for constraint in &self.geo.constraints {
            let selected = self.selection.contains(&Pick::Constraint(constraint.id));
            if let Some(dim) = self.dimension_layout(&constraint.kind, upp * 24.0) {
                let stroke = Stroke::new(1.0, if selected { theme::SELECT } else { theme::MUTED.gamma_multiply(0.8) });
                for [a, b] in &dim.lines {
                    if let (Some(a), Some(b)) = (screen(*a), screen(*b)) {
                        painter.line_segment([a, b], stroke);
                    }
                }
                if let Some(at) = screen(dim.label) {
                    if editing != Some(constraint.id) {
                        let galley = painter.layout_no_wrap(dim.text.clone(), FontId::proportional(12.5), theme::TEXT);
                        let pill = Rect::from_center_size(at, galley.size() + egui::vec2(12.0, 6.0));
                        painter.rect_filled(pill, 5.0, theme::RAISED);
                        painter.rect_stroke(pill, 5.0, Stroke::new(1.0, if selected { theme::SELECT } else { theme::BORDER }), egui::StrokeKind::Inside);
                        painter.galley(pill.center() - galley.size() / 2.0, galley, theme::TEXT);
                        labels.push((constraint.id, pill));
                    } else {
                        labels.push((constraint.id, Rect::from_center_size(at, egui::vec2(84.0, 26.0))));
                    }
                }
            } else if let Some((anchor, glyph)) = self.relation_badge(&constraint.kind) {
                let Some(base) = screen(anchor) else { continue };
                let key = (base.x.round() as i32 / 4, base.y.round() as i32 / 4);
                let slot = stacked.entry(key).or_insert(0.0);
                let center = base + egui::vec2(13.0 + *slot * 17.0, -13.0);
                *slot += 1.0;
                let badge = Rect::from_center_size(center, egui::vec2(15.0f32.max(glyph.chars().count() as f32 * 6.0 + 6.0), 15.0));
                painter.rect_filled(badge, 4.0, if selected { theme::SELECT } else { theme::GOOD.gamma_multiply(0.22) });
                painter.text(badge.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(10.5), if selected { theme::VIEWPORT } else { theme::GOOD });
                labels.push((constraint.id, badge));
            }
        }

        // What the current tool is about to do.
        if let (Some(pos), true) = (pointer, self.dim_edit.is_none() && self.tool != Tool::Select && self.tool != Tool::Dimension) {
            if let Some((snap_id, at, inferred)) = self.snap(pos, camera, rect) {
                let preview = Stroke::new(1.5, theme::ACCENT.gamma_multiply(0.75));
                let Some(cursor) = screen(at) else { return labels };
                if snap_id.is_some() {
                    painter.circle_stroke(cursor, 7.0, Stroke::new(1.5, theme::SELECT));
                }
                if let Some(anchor) = self.anchor {
                    let Some(start) = screen(anchor.at) else { return labels };
                    match self.tool {
                        Tool::Line => {
                            painter.line_segment([start, cursor], preview);
                            if let Some(relation) = inferred {
                                let text = if relation == Relation::Horizontal { "Horizontal" } else { "Vertical" };
                                painter.text(cursor + egui::vec2(14.0, -14.0), Align2::LEFT_BOTTOM, text, FontId::proportional(11.5), theme::GOOD);
                            }
                            let len = length(sub(at, anchor.at));
                            painter.text(start.lerp(cursor, 0.5) + egui::vec2(10.0, 12.0), Align2::LEFT_TOP, format_value((len * 100.0).round() / 100.0), FontId::proportional(11.5), theme::MUTED);
                        }
                        Tool::Rectangle => {
                            let pts: Vec<Pos2> = [anchor.at, [at[0], anchor.at[1]], at, [anchor.at[0], at[1]], anchor.at].into_iter().filter_map(screen).collect();
                            painter.line(pts, preview);
                            let size = format!("{} × {}", format_value(((at[0] - anchor.at[0]).abs() * 100.0).round() / 100.0), format_value(((at[1] - anchor.at[1]).abs() * 100.0).round() / 100.0));
                            painter.text(cursor + egui::vec2(14.0, 14.0), Align2::LEFT_TOP, size, FontId::proportional(11.5), theme::MUTED);
                        }
                        Tool::Circle => {
                            let r = length(sub(at, anchor.at));
                            let pts: Vec<Pos2> = (0..=72).map(|k| (k as f64 / 72.0 * std::f64::consts::TAU).sin_cos()).filter_map(|(s, c)| screen([anchor.at[0] + r * c, anchor.at[1] + r * s])).collect();
                            painter.line(pts, preview);
                            painter.text(cursor + egui::vec2(14.0, 14.0), Align2::LEFT_TOP, format!("Ø {}", format_value((r * 200.0).round() / 100.0)), FontId::proportional(11.5), theme::MUTED);
                        }
                        _ => {}
                    }
                    painter.circle_filled(start, 3.2, theme::ACCENT);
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
        egui::Area::new(egui::Id::unique("dimension editor")).order(egui::Order::Foreground).fixed_pos(rect.left_top()).show(ctx, |ui| {
            egui::Frame::new().fill(theme::RAISED).stroke(Stroke::new(1.5, theme::ACCENT)).corner_radius(6).inner_margin(2).show(ui, |ui| {
                let response = ui.add(egui::TextEdit::singleline(&mut edit.text).desired_width(76.0).frame(egui::Frame::NONE).margin(egui::vec2(6.0, 4.0)));
                if edit.needs_focus {
                    response.request_focus();
                    edit.needs_focus = false;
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

    /// Where to draw a dimension: its lines, where its value sits, and the value text.
    fn dimension_layout(&self, kind: &K, offset: f64) -> Option<DimensionLayout> {
        let g = &self.geo;
        let perp = |d: V2| [-d[1], d[0]];
        match kind {
            K::Distance { a, b, value } => {
                let (pa, pb) = (g.point(*a)?, g.point(*b)?);
                let n = mul(perp(unit(sub(pb, pa))), offset);
                let (qa, qb) = (add(pa, n), add(pb, n));
                Some(DimensionLayout { lines: vec![[pa, add(pa, mul(n, 1.15))], [pb, add(pb, mul(n, 1.15))], [qa, qb]], label: mul(add(qa, qb), 0.5), text: format_value(*value) })
            }
            K::HorizontalDistance { a, b, value } => {
                let (pa, pb) = (g.point(*a)?, g.point(*b)?);
                let y = pa[1].max(pb[1]) + offset;
                Some(DimensionLayout { lines: vec![[pa, [pa[0], y]], [pb, [pb[0], y]], [[pa[0], y], [pb[0], y]]], label: [(pa[0] + pb[0]) / 2.0, y], text: format_value(*value) })
            }
            K::VerticalDistance { a, b, value } => {
                let (pa, pb) = (g.point(*a)?, g.point(*b)?);
                let x = pa[0].max(pb[0]) + offset;
                Some(DimensionLayout { lines: vec![[pa, [x, pa[1]]], [pb, [x, pb[1]]], [[x, pa[1]], [x, pb[1]]]], label: [x, (pa[1] + pb[1]) / 2.0], text: format_value(*value) })
            }
            K::PointLineDistance { point, line, value } => {
                let p = g.point(*point)?;
                let CurveKind::Line { a, b } = g.curve(*line)?.kind else { return None };
                let (pa, pb) = (g.point(a)?, g.point(b)?);
                let d = unit(sub(pb, pa));
                let t = (p[0] - pa[0]) * d[0] + (p[1] - pa[1]) * d[1];
                let foot = add(pa, mul(d, t));
                Some(DimensionLayout { lines: vec![[p, foot]], label: mul(add(p, foot), 0.5), text: format_value(*value) })
            }
            K::Radius { circle, value } | K::Diameter { circle, value } => {
                let center = match g.curve(*circle)?.kind {
                    CurveKind::Circle { center, .. } | CurveKind::Arc { center, .. } => g.point(center)?,
                    CurveKind::Line { .. } => return None,
                };
                let r = g.radius(*circle)?;
                let dir = [std::f64::consts::FRAC_1_SQRT_2, std::f64::consts::FRAC_1_SQRT_2];
                let rim = add(center, mul(dir, r));
                let diameter = matches!(kind, K::Diameter { .. });
                let from = if diameter { sub(center, mul(dir, r)) } else { center };
                let label = add(rim, mul(dir, offset * 0.9));
                Some(DimensionLayout { lines: vec![[from, label]], label, text: format!("{} {}", if diameter { "Ø" } else { "R" }, format_value(*value)) })
            }
            K::Angle { a, b, value } => {
                let CurveKind::Line { a: a1, b: a2 } = g.curve(*a)?.kind else { return None };
                let CurveKind::Line { a: b1, b: b2 } = g.curve(*b)?.kind else { return None };
                let (p, d1, d2) = (g.point(a1)?, unit(sub(g.point(a2)?, g.point(a1)?)), unit(sub(g.point(b2)?, g.point(b1)?)));
                Some(DimensionLayout { lines: vec![], label: add(p, mul(unit(add(d1, d2)), offset * 2.0)), text: format!("{}°", format_value(*value)) })
            }
            _ => None,
        }
    }

    /// Where a relation's badge sits and what it says.
    fn relation_badge(&self, kind: &K) -> Option<(V2, &'static str)> {
        let g = &self.geo;
        let mid = |line: Id| -> Option<V2> {
            let CurveKind::Line { a, b } = g.curve(line)?.kind else { return None };
            // A third of the way along: the middle belongs to the line's dimension.
            let (a, b) = (g.point(a)?, g.point(b)?);
            Some(add(a, mul(sub(b, a), 0.3)))
        };
        Some(match kind {
            K::Horizontal { line } => (mid(*line)?, "H"),
            K::Vertical { line } => (mid(*line)?, "V"),
            K::HorizontalPoints { a, .. } => (g.point(*a)?, "H"),
            K::VerticalPoints { a, .. } => (g.point(*a)?, "V"),
            K::Parallel { a, .. } => (mid(*a)?, "//"),
            K::Perpendicular { a, .. } => (mid(*a)?, "90°"),
            K::EqualLength { a, .. } => (mid(*a)?, "="),
            K::EqualRadius { a, .. } => match g.curve(*a)?.kind {
                CurveKind::Circle { center, .. } | CurveKind::Arc { center, .. } => (g.point(center)?, "="),
                CurveKind::Line { .. } => return None,
            },
            K::Tangent { line, .. } => (mid(*line)?, "T"),
            K::Midpoint { point, .. } => (g.point(*point)?, "M"),
            K::PointOnLine { point, .. } | K::PointOnCircle { point, .. } => (g.point(*point)?, "on"),
            K::Coincident { a, .. } => (g.point(*a)?, "C"),
            K::Fixed { point } => (g.point(*point)?, "F"),
            _ => return None,
        })
    }
}

struct DimensionLayout {
    lines: Vec<[V2; 2]>,
    label: V2,
    text: String,
}

fn point_line_distance(g: &SketchGeometry, point: Id, line: Id) -> Option<f64> {
    let p = g.point(point)?;
    let CurveKind::Line { a, b } = g.curve(line)?.kind else { return None };
    let (pa, pb) = (g.point(a)?, g.point(b)?);
    let d = unit(sub(pb, pa));
    Some(((p[0] - pa[0]) * d[1] - (p[1] - pa[1]) * d[0]).abs())
}

fn distance_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() < 1e-6 { 0.0 } else { ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0) };
    p.distance(a + ab * t)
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
    fn at(s: &SketchSession, camera: &Camera, rect: Rect, p: V2) -> Pos2 {
        s.to_screen(p, camera, rect).unwrap()
    }

    #[test]
    fn screen_and_sketch_coordinates_round_trip() {
        let (s, camera, rect) = session();
        let p = s.from_screen(at(&s, &camera, rect, [12.5, -7.25]), &camera, rect).unwrap();
        assert!((p[0] - 12.5).abs() < 1e-3 && (p[1] + 7.25).abs() < 1e-3, "{p:?}");
    }

    #[test]
    fn line_tool_draws_a_closed_outline_with_inferred_relations() {
        let (mut s, camera, rect) = session();
        s.set_tool(Tool::Line);
        // Start on the origin, go right (nearly level), up, and back to the start.
        for p in [[0.0, 0.0], [40.0, 0.4], [40.3, 30.0], [0.0, 0.0]] {
            let pos = at(&s, &camera, rect, p);
            s.place(pos, &camera, rect);
        }
        assert_eq!(s.geo.curves.len(), 3);
        assert_eq!(s.geo.points.len(), 2, "the origin is reused, not duplicated");
        // The nearly-level and nearly-upright segments were snapped and constrained.
        assert!(s.geo.constraints.iter().any(|c| matches!(c.kind, K::Horizontal { .. })));
        assert!(s.geo.constraints.iter().any(|c| matches!(c.kind, K::Vertical { .. })));
        assert!(s.anchor.is_none(), "closing the outline ends the chain");
        assert_eq!(sketch::profiles(&s.finished_geometry()).unwrap().len(), 1);
        // Undo removes the last segment.
        s.undo();
        assert_eq!(s.geo.curves.len(), 2);
    }

    #[test]
    fn rectangle_circle_dimension_and_relations() {
        let (mut s, camera, rect) = session();
        s.set_tool(Tool::Rectangle);
        for p in [[0.0, 0.0], [50.0, 30.0]] {
            let pos = at(&s, &camera, rect, p);
            s.place(pos, &camera, rect);
        }
        assert_eq!((s.geo.curves.len(), s.geo.constraints.len()), (4, 4));
        assert_eq!(s.report.dof, 2, "pinned to the origin; only width and height are free");

        s.set_tool(Tool::Circle);
        for p in [[20.0, 15.0], [26.0, 15.0]] {
            let pos = at(&s, &camera, rect, p);
            s.place(pos, &camera, rect);
        }
        let circle = s.geo.curves.last().unwrap().id;
        assert!((s.geo.radius(circle).unwrap() - 6.0).abs() < 1e-2);

        // Dimension the bottom line to 60: click it, type the value.
        s.set_tool(Tool::Dimension);
        let hit = s.hit_test(at(&s, &camera, rect, [25.0, 0.0]), &camera, rect);
        assert!(matches!(hit, Some(Pick::Curve(_))), "{hit:?}");
        s.dimension_click(hit);
        s.dim_edit.as_mut().expect("the value box opens").text = "60".into();
        s.apply_dim_edit();
        let corner = s.geo.points.iter().map(|p| p.at[0]).fold(0.0, f64::max);
        assert!((corner - 60.0).abs() < 1e-6);
        assert_eq!(s.report.dof, 4, "height, plus the circle's position and size");

        // A second, conflicting dimension on the same line is refused and leaves no trace.
        s.dimension_click(hit);
        assert!(s.message.take().is_some());
        assert_eq!(s.geo.constraints.iter().filter(|c| matches!(c.kind, K::Distance { .. })).count(), 1);

        // Relations follow the selection: one line + one circle allows only Tangent.
        s.set_tool(Tool::Select);
        s.selection = vec![hit.unwrap(), Pick::Curve(circle)];
        assert!(s.can_relate(Relation::Tangent) && !s.can_relate(Relation::Parallel) && !s.can_relate(Relation::Horizontal));
        s.relate(Relation::Tangent);
        let center = match s.geo.curve(circle).unwrap().kind {
            CurveKind::Circle { center, .. } => s.geo.point(center).unwrap(),
            _ => unreachable!(),
        };
        assert!((center[1] - s.geo.radius(circle).unwrap()).abs() < 1e-6, "the circle now rests on the bottom line");

        // Deleting the circle removes its centre point and the tangent relation with it.
        s.selection = vec![Pick::Curve(circle)];
        s.delete_selection();
        assert_eq!(s.geo.curves.len(), 4);
        assert!(!s.geo.constraints.iter().any(|c| matches!(c.kind, K::Tangent { .. })));
        assert_eq!(s.geo.points.len(), 3);
    }
}
