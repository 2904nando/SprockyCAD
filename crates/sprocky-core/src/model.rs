//! The document: an ordered list of features. Units are millimetres.
//! The on-disk format is this structure as JSON, so files are diffable.

use crate::error::SprockyError;
use crate::kernel::Frame;
use crate::sketch::SketchGeometry;
use serde::{Deserialize, Serialize};

pub type Vec2 = [f64; 2];
pub type Vec3 = [f64; 3];

pub const FORMAT_VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Document {
    pub version: u32,
    pub units: String,
    pub features: Vec<Feature>,
}

impl Default for Document {
    fn default() -> Self {
        Self { version: FORMAT_VERSION, units: "mm".into(), features: Vec::new() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Feature {
    /// Unique name. Leave empty to have one generated ("sketch1", "extrude2").
    #[serde(default)]
    pub id: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub suppressed: bool,
    #[serde(flatten)]
    pub kind: FeatureKind,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FeatureKind {
    /// A sketch on a plane. Produces no solid by itself. Give either explicit
    /// `profiles`, or `geometry` (points, curves and constraints) which is solved
    /// and whose closed outlines become the profiles.
    Sketch {
        plane: Plane,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        profiles: Vec<Profile>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        geometry: Option<SketchGeometry>,
    },
    /// Pushes a sketch along its plane normal. `op: "cut"` is an extruded cut.
    Extrude {
        sketch: String,
        extent: Extent,
        #[serde(default)]
        op: Op,
        /// Go against the plane normal instead of along it.
        #[serde(default)]
        reverse: bool,
    },
    /// Turns a sketch about an axis lying in its plane. `angle` is in degrees,
    /// up to a full turn. `axis` is two points in sketch coordinates; left out,
    /// the sketch's one centerline (construction line) is the axis.
    Revolve {
        sketch: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        axis: Option<[Vec2; 2]>,
        #[serde(default = "full_turn")]
        angle: f64,
        #[serde(default)]
        op: Op,
        #[serde(default)]
        reverse: bool,
    },
    /// Repeats what an earlier extrude or revolve did, `count` times in all, `spacing` apart along `direction`.
    LinearPattern { feature: String, direction: Vec3, spacing: f64, count: usize },
    /// Repeats an earlier extrude or revolve `count` times in all around an axis, spread over `angle` degrees.
    CircularPattern {
        feature: String,
        origin: Vec3,
        axis: Vec3,
        count: usize,
        #[serde(default = "full_turn")]
        angle: f64,
    },
    /// Repeats an earlier extrude or revolve mirrored across the plane through `point` with normal `normal`.
    Mirror { feature: String, point: Vec3, normal: Vec3 },
    /// Moves the closed outline of sketch `profile` along the open or closed curve drawn in sketch `path`.
    Sweep {
        profile: String,
        path: String,
        #[serde(default)]
        op: Op,
    },
    /// Joins the outlines of two or more sketches, in order, with a smooth skin (or flat panels if `ruled`).
    Loft {
        sketches: Vec<String>,
        #[serde(default)]
        ruled: bool,
        #[serde(default)]
        op: Op,
    },
    /// Hollows the body, leaving walls of `thickness`. Each entry of `open`
    /// is a point on a face to remove, which becomes an opening.
    Shell { thickness: f64, open: Vec<Vec3> },
    /// Drills holes straight into the body from a plane, one at each of `centers`
    /// (in the plane's coordinates). They go against the plane's normal, which is
    /// into the material when the plane lies on the face being drilled.
    Hole {
        plane: Plane,
        centers: Vec<Vec2>,
        diameter: f64,
        /// How deep, from the plane. Left out: right through the body.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        depth: Option<f64>,
        /// A wider flat-bottomed recess at the top, for a screw head.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        counterbore: Option<Counterbore>,
        /// A cone at the top, for a countersunk screw head.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        countersink: Option<Countersink>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        reverse: bool,
    },
    /// Rounds edges of the body. Each entry of `edges` is any point on the edge meant.
    Fillet { edges: Vec<Vec3>, radius: f64 },
    /// Bevels edges of the body, taking `distance` off each neighbouring face.
    Chamfer { edges: Vec<Vec3>, distance: f64 },
}

fn full_turn() -> f64 {
    360.0
}

impl FeatureKind {
    pub fn type_name(&self) -> &'static str {
        match self {
            FeatureKind::Sketch { .. } => "sketch",
            FeatureKind::Extrude { .. } => "extrude",
            FeatureKind::Revolve { .. } => "revolve",
            FeatureKind::Shell { .. } => "shell",
            FeatureKind::Hole { .. } => "hole",
            FeatureKind::LinearPattern { .. } => "linear_pattern",
            FeatureKind::CircularPattern { .. } => "circular_pattern",
            FeatureKind::Mirror { .. } => "mirror",
            FeatureKind::Sweep { .. } => "sweep",
            FeatureKind::Loft { .. } => "loft",
            FeatureKind::Fillet { .. } => "fillet",
            FeatureKind::Chamfer { .. } => "chamfer",
        }
    }
}

/// Sketch planes. `xy` is Front, `xz` is Top, `yz` is Right.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Plane {
    Xy,
    Xz,
    Yz,
    /// A plane parallel to `plane`, moved `distance` along its normal.
    Offset { plane: Box<Plane>, distance: f64 },
    Custom { origin: Vec3, x_axis: Vec3, normal: Vec3 },
}

impl Plane {
    pub fn frame(&self) -> Result<Frame, SprockyError> {
        match self {
            Plane::Xy => Ok(Frame { origin: [0.0; 3], x: [1.0, 0.0, 0.0], y: [0.0, 1.0, 0.0], normal: [0.0, 0.0, 1.0] }),
            Plane::Xz => Ok(Frame { origin: [0.0; 3], x: [1.0, 0.0, 0.0], y: [0.0, 0.0, 1.0], normal: [0.0, -1.0, 0.0] }),
            Plane::Yz => Ok(Frame { origin: [0.0; 3], x: [0.0, 1.0, 0.0], y: [0.0, 0.0, 1.0], normal: [1.0, 0.0, 0.0] }),
            Plane::Offset { plane, distance } => {
                let mut f = plane.frame()?;
                for i in 0..3 {
                    f.origin[i] += f.normal[i] * distance;
                }
                Ok(f)
            }
            Plane::Custom { origin, x_axis, normal } => {
                let n = normalize(*normal).ok_or_else(|| SprockyError::new("invalid_plane", "plane normal has zero length"))?;
                // Make x exactly perpendicular to the normal.
                let d = dot(*x_axis, n);
                let x = normalize([x_axis[0] - d * n[0], x_axis[1] - d * n[1], x_axis[2] - d * n[2]])
                    .ok_or_else(|| SprockyError::new("invalid_plane", "x_axis is zero or parallel to the normal"))?;
                Ok(Frame { origin: *origin, x, y: cross(n, x), normal: n })
            }
        }
    }
}

/// One region of material: an outer boundary and optional holes.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Profile {
    pub outer: Loop,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Loop>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Counterbore {
    pub diameter: f64,
    pub depth: f64,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Countersink {
    /// Across the top of the cone.
    pub diameter: f64,
    /// The cone's full angle in degrees; 90 for metric screws, 82 for inch.
    #[serde(default = "ninety")]
    pub angle: f64,
}

fn ninety() -> f64 {
    90.0
}

/// A closed 2D curve in sketch coordinates.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Loop {
    Rect { min: Vec2, max: Vec2 },
    Circle { center: Vec2, radius: f64 },
    /// Straight edges through the points; closes back to the first point.
    Polygon { points: Vec<Vec2> },
    /// Smooth closed spline through the points (do not repeat the first point).
    Spline { points: Vec<Vec2> },
    /// Lines, arcs and splines chained from `start`; closes back to `start`.
    Path { start: Vec2, segments: Vec<Segment> },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Segment {
    Line { to: Vec2 },
    /// Circular arc passing through `via` and ending at `to`.
    Arc { via: Vec2, to: Vec2 },
    /// Spline through the `through` points, ending at `to`.
    Spline { through: Vec<Vec2>, to: Vec2 },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Extent {
    /// `distance` from the sketch plane.
    Blind { distance: f64 },
    /// `distance` in total, half on each side of the sketch plane.
    Symmetric { distance: f64 },
    /// Through the whole body in the extrude direction (cut and intersect only).
    ThroughAll,
    /// Through the whole body on both sides of the plane (cut and intersect only).
    ThroughAllBoth,
    /// From the sketch plane up to the plane through `point` with normal
    /// `normal` (a flat face of the body, say). The direction is found
    /// automatically; `reverse` is ignored.
    UpTo { point: Vec3, normal: Vec3 },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    /// Create the body, or join to it if one exists.
    #[default]
    Add,
    Cut,
    Intersect,
}

// ---------------------------------------------------------------------------
// Validation: everything that can be checked without a geometry kernel.

fn finite2(p: &Vec2) -> bool {
    p[0].is_finite() && p[1].is_finite()
}

impl Loop {
    fn validate(&self) -> Result<(), SprockyError> {
        let bad = |m: &str| Err(SprockyError::new("invalid_profile", m));
        match self {
            Loop::Rect { min, max } => {
                if !finite2(min) || !finite2(max) {
                    return bad("rect has a non-finite coordinate");
                }
                if max[0] <= min[0] || max[1] <= min[1] {
                    return bad("rect needs max greater than min on both axes");
                }
            }
            Loop::Circle { center, radius } => {
                if !finite2(center) || !radius.is_finite() || *radius <= 0.0 {
                    return bad("circle needs a finite center and a radius above zero");
                }
            }
            Loop::Polygon { points } => {
                if points.len() < 3 || !points.iter().all(finite2) {
                    return bad("polygon needs at least 3 finite points");
                }
            }
            Loop::Spline { points } => {
                if points.len() < 3 || !points.iter().all(finite2) {
                    return bad("spline needs at least 3 finite points");
                }
                if points.first() == points.last() {
                    return bad("closed spline must not repeat its first point at the end");
                }
            }
            Loop::Path { start, segments } => {
                if segments.is_empty() || !finite2(start) {
                    return bad("path needs a finite start and at least one segment");
                }
                for s in segments {
                    let ok = match s {
                        Segment::Line { to } => finite2(to),
                        Segment::Arc { via, to } => finite2(via) && finite2(to),
                        Segment::Spline { through, to } => !through.is_empty() && through.iter().all(finite2) && finite2(to),
                    };
                    if !ok {
                        return bad("path segment has a non-finite point, or a spline segment with no through points");
                    }
                }
            }
        }
        Ok(())
    }
}

/// Check a feature list, and fill in missing ids. Returns the first problem.
pub fn validate(features: &mut [Feature]) -> Result<(), SprockyError> {
    for i in 0..features.len() {
        if features[i].id.is_empty() {
            let base = features[i].kind.type_name();
            let mut n = i + 1;
            loop {
                let candidate = format!("{base}{n}");
                if !features.iter().any(|f| f.id == candidate) {
                    features[i].id = candidate;
                    break;
                }
                n += 1;
            }
        }
        let id = features[i].id.clone();
        if features[..i].iter().any(|f| f.id == id) {
            return Err(SprockyError::new("duplicate_id", format!("feature id '{id}' is used twice")).feature(&id));
        }
        match &features[i].kind {
            FeatureKind::Sketch { plane, profiles, geometry } => {
                plane.frame().map_err(|e| e.feature(&id))?;
                if let Some(geometry) = geometry {
                    geometry.validate().map_err(|m| SprockyError::new("invalid_sketch", m).feature(&id))?;
                } else if profiles.is_empty() {
                    return Err(SprockyError::new("invalid_profile", "sketch has neither profiles nor geometry").feature(&id));
                }
                for p in profiles {
                    p.outer.validate().map_err(|e| e.feature(&id))?;
                    for h in &p.holes {
                        h.validate().map_err(|e| e.feature(&id))?;
                    }
                }
            }
            FeatureKind::Extrude { sketch, extent, op, .. } => {
                match features[..i].iter().find(|f| &f.id == sketch) {
                    Some(f) if matches!(f.kind, FeatureKind::Sketch { .. }) => {}
                    Some(_) => {
                        return Err(SprockyError::new("bad_reference", format!("'{sketch}' is not a sketch")).feature(&id));
                    }
                    None => {
                        return Err(SprockyError::new("bad_reference", format!("no sketch named '{sketch}' before this feature"))
                            .feature(&id)
                            .hint("add the sketch first, or fix the 'sketch' field"));
                    }
                }
                match extent {
                    Extent::Blind { distance } | Extent::Symmetric { distance } => {
                        if !distance.is_finite() || *distance <= 0.0 {
                            return Err(SprockyError::new("invalid_extent", "distance must be a finite number above zero")
                                .feature(&id)
                                .hint("use 'reverse': true to go the other way"));
                        }
                    }
                    Extent::UpTo { point, normal } => {
                        if !point.iter().chain(normal).all(|v| v.is_finite()) || dot(*normal, *normal) < 1e-12 {
                            return Err(SprockyError::new("invalid_extent", "up_to needs a finite point and a normal that is not zero").feature(&id));
                        }
                    }
                    Extent::ThroughAll | Extent::ThroughAllBoth => {
                        if *op == Op::Add {
                            return Err(SprockyError::new("invalid_extent", "through_all only works with op 'cut' or 'intersect'")
                                .feature(&id)
                                .hint("use a blind or symmetric extent to add material"));
                        }
                    }
                }
            }
            FeatureKind::Revolve { sketch, axis, angle, .. } => {
                if !features[..i].iter().any(|f| &f.id == sketch && matches!(f.kind, FeatureKind::Sketch { .. })) {
                    return Err(SprockyError::new("bad_reference", format!("no sketch named '{sketch}' before this feature")).feature(&id));
                }
                if !angle.is_finite() || *angle <= 0.0 || *angle > 360.0 {
                    return Err(SprockyError::new("invalid_extent", "the angle must be above 0 and at most 360 degrees").feature(&id));
                }
                if let Some([a, b]) = axis {
                    if !finite2(a) || !finite2(b) || (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-9 {
                        return Err(SprockyError::new("invalid_axis", "the axis needs two different finite points").feature(&id));
                    }
                }
            }
            FeatureKind::LinearPattern { feature, .. } | FeatureKind::CircularPattern { feature, .. } | FeatureKind::Mirror { feature, .. } => {
                if !features[..i].iter().any(|f| &f.id == feature && matches!(f.kind, FeatureKind::Extrude { .. } | FeatureKind::Revolve { .. })) {
                    return Err(SprockyError::new("bad_reference", format!("no extrude or revolve named '{feature}' before this feature")).feature(&id).hint("patterns and mirrors repeat an extrude or a revolve"));
                }
                let (vector, ok) = match &features[i].kind {
                    FeatureKind::LinearPattern { direction, spacing, count, .. } => (*direction, spacing.is_finite() && spacing.abs() > 1e-9 && (2..=500).contains(count)),
                    FeatureKind::CircularPattern { origin, axis, count, angle, .. } => (*axis, origin.iter().all(|v| v.is_finite()) && (2..=500).contains(count) && angle.is_finite() && *angle > 0.0 && *angle <= 360.0),
                    FeatureKind::Mirror { point, normal, .. } => (*normal, point.iter().all(|v| v.is_finite())),
                    _ => unreachable!(),
                };
                if !ok || !vector.iter().all(|v| v.is_finite()) || dot(vector, vector) < 1e-12 {
                    return Err(SprockyError::new("invalid_pattern", "a pattern needs a count from 2 to 500, a spacing or angle that is not zero, and a direction that is not zero").feature(&id));
                }
            }
            FeatureKind::Sweep { profile, path, .. } => {
                for sketch in [profile, path] {
                    if !features[..i].iter().any(|f| &f.id == sketch && matches!(f.kind, FeatureKind::Sketch { .. })) {
                        return Err(SprockyError::new("bad_reference", format!("no sketch named '{sketch}' before this feature")).feature(&id));
                    }
                }
            }
            FeatureKind::Loft { sketches, .. } => {
                if sketches.len() < 2 {
                    return Err(SprockyError::new("invalid_loft", "a loft joins at least two sketches").feature(&id));
                }
                for sketch in sketches {
                    if !features[..i].iter().any(|f| &f.id == sketch && matches!(f.kind, FeatureKind::Sketch { .. })) {
                        return Err(SprockyError::new("bad_reference", format!("no sketch named '{sketch}' before this feature")).feature(&id));
                    }
                }
            }
            FeatureKind::Hole { plane, centers, diameter, depth, counterbore, countersink, .. } => {
                plane.frame()?;
                let positive = |v: f64| v.is_finite() && v > 0.0;
                let problem = if centers.is_empty() || !centers.iter().flatten().all(|v| v.is_finite()) {
                    Some("a hole needs at least one centre")
                } else if !positive(*diameter) || depth.is_some_and(|d| !positive(d)) {
                    Some("the diameter and depth must be positive")
                } else if counterbore.is_some() && countersink.is_some() {
                    Some("a hole is counterbored or countersunk, not both")
                } else if counterbore.is_some_and(|c| !positive(c.depth) || !(c.diameter > *diameter) || depth.is_some_and(|d| c.depth >= d)) {
                    Some("a counterbore must be wider than the hole and shallower than it")
                } else if countersink.is_some_and(|c| !(c.diameter > *diameter) || !(c.angle > 0.0 && c.angle < 180.0)) {
                    Some("a countersink must be wider than the hole, with an angle between 0 and 180 degrees")
                } else {
                    None
                };
                if let Some(problem) = problem {
                    return Err(SprockyError::new("invalid_hole", problem).feature(&id).hint("e.g. {\"type\":\"hole\",\"plane\":\"xy\",\"centers\":[[10,10]],\"diameter\":5}"));
                }
            }
            FeatureKind::Shell { thickness, open } => {
                if !thickness.is_finite() || *thickness <= 0.0 || !open.iter().flatten().all(|v| v.is_finite()) {
                    return Err(SprockyError::new("invalid_size", "the thickness must be a finite number above zero, and the open faces finite points").feature(&id));
                }
            }
            FeatureKind::Fillet { edges, radius: size } | FeatureKind::Chamfer { edges, distance: size } => {
                if edges.is_empty() || !edges.iter().flatten().all(|v| v.is_finite()) {
                    return Err(SprockyError::new("invalid_edges", "give at least one edge, as a finite point on it").feature(&id));
                }
                if !size.is_finite() || *size <= 0.0 {
                    return Err(SprockyError::new("invalid_size", "the radius or distance must be a finite number above zero").feature(&id));
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Small vector helpers (kept here so the core has no maths dependency).

pub fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn scale(a: Vec3, s: f64) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn normalize(a: Vec3) -> Option<Vec3> {
    let len = dot(a, a).sqrt();
    if len.is_finite() && len > 1e-12 {
        Some(scale(a, 1.0 / len))
    } else {
        None
    }
}
