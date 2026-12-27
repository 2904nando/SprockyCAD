//! The rebuild engine: applies commands atomically and recomputes only what changed.

use crate::command::{Command, ExportFormat, RebuildStats, Response, State};
use crate::error::SprockyError;
use crate::kernel::{BodyProps, BoolOp, Frame, Kernel, RenderMesh};
use crate::sketch::{self, SketchGeometry, SolveReport, Status};
use crate::model::{dot, scale, validate, Document, Extent, Feature, FeatureKind, Op, Profile, Vec2, Vec3, FORMAT_VERSION};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::time::Instant;

/// The body as it stands after one feature, plus a key covering that feature
/// and everything before it. Same key means same geometry, so it can be reused.
struct Cached<S> {
    key: u64,
    body: Option<Rc<S>>,
}

pub struct Engine<K: Kernel> {
    kernel: K,
    features: Vec<Feature>,
    cache: Vec<Cached<K::Solid>>,
    props: Option<BodyProps>,
    stats: RebuildStats,
    undo: Vec<Vec<Feature>>,
    redo: Vec<Vec<Feature>>,
    /// Set by a command that rebuilt the model; read once by `apply`.
    rebuilt: bool,
    last_sketch: Option<SolveReport>,
}

const UNDO_LIMIT: usize = 256;

impl<K: Kernel> Engine<K> {
    pub fn new(kernel: K) -> Self {
        Self { kernel, features: Vec::new(), cache: Vec::new(), props: None, stats: RebuildStats::default(), undo: Vec::new(), redo: Vec::new(), rebuilt: false, last_sketch: None }
    }

    pub fn features(&self) -> &[Feature] {
        &self.features
    }

    pub fn document(&self) -> Document {
        Document { version: FORMAT_VERSION, units: "mm".into(), features: self.features.clone() }
    }

    pub fn body(&self) -> Option<&K::Solid> {
        self.cache.last().and_then(|c| c.body.as_deref())
    }

    pub fn state(&self) -> State {
        State {
            feature_count: self.features.len(),
            body: self.props.clone(),
            rebuild: self.stats.clone(),
            can_undo: !self.undo.is_empty(),
            can_redo: !self.redo.is_empty(),
        }
    }

    /// Apply one command. A command that fails leaves the model exactly as it was.
    pub fn apply(&mut self, command: Command) -> Response {
        let wants_features = matches!(command, Command::State | Command::Open { .. });
        self.rebuilt = false;
        self.last_sketch = None;
        // A bug in the program or the kernel must not take the model with it: it becomes an error like any other.
        // Nothing here is changed until a command has wholly succeeded, so the model is as it was before.
        let result = crate::crash::guard(|| {
            crate::crash::tripwire();
            self.run(command)
        })
        .unwrap_or_else(|crash| Err(SprockyError::new("internal_error", format!("SprockyCAD hit an error it did not expect, and left the model as it was: {}", crash.message))));
        let mut state = self.state();
        if !self.rebuilt {
            state.rebuild = RebuildStats::default(); // this command did no rebuilding
        }
        match result {
            Ok(()) => Response { ok: true, error: None, state, sketch: self.last_sketch.take(), features: wants_features.then(|| self.features.clone()) },
            Err(e) => Response { ok: false, error: Some(e), state, sketch: None, features: None },
        }
    }

    fn run(&mut self, command: Command) -> Result<(), SprockyError> {
        match command {
            Command::Add { mut feature } => {
                self.solve_sketch(&mut feature)?;
                let mut next = self.features.clone();
                next.push(feature);
                self.commit(next)
            }
            Command::Update { mut feature } => {
                self.solve_sketch(&mut feature)?;
                let mut next = self.features.clone();
                let slot = next.iter_mut().find(|f| f.id == feature.id).ok_or_else(|| not_found(&feature.id))?;
                *slot = feature;
                self.commit(next)
            }
            Command::Delete { id } => {
                let mut next = self.features.clone();
                let index = next.iter().position(|f| f.id == id).ok_or_else(|| not_found(&id))?;
                next.remove(index);
                self.commit(next).map_err(|e| match e.code.as_str() {
                    "bad_reference" => e.hint(format!("'{id}' is still used; delete the feature that uses it first")),
                    _ => e,
                })
            }
            Command::Suppress { id, suppressed } => {
                let mut next = self.features.clone();
                next.iter_mut().find(|f| f.id == id).ok_or_else(|| not_found(&id))?.suppressed = suppressed;
                self.commit(next)
            }
            Command::Clear => self.commit(Vec::new()),
            Command::Undo => {
                let previous = self.undo.pop().ok_or_else(|| SprockyError::new("nothing_to_undo", "nothing to undo"))?;
                let current = std::mem::take(&mut self.features);
                match self.rebuild(previous) {
                    Ok(()) => {
                        self.redo.push(current);
                        Ok(())
                    }
                    Err(e) => {
                        self.features = current;
                        Err(e)
                    }
                }
            }
            Command::Redo => {
                let next = self.redo.pop().ok_or_else(|| SprockyError::new("nothing_to_redo", "nothing to redo"))?;
                let current = std::mem::take(&mut self.features);
                match self.rebuild(next) {
                    Ok(()) => {
                        self.undo.push(current);
                        Ok(())
                    }
                    Err(e) => {
                        self.features = current;
                        Err(e)
                    }
                }
            }
            Command::State => Ok(()),
            Command::Open { path } => {
                let text = std::fs::read_to_string(&path).map_err(|e| io_error(&path, e))?;
                let doc: Document = serde_json::from_str(&text).map_err(|e| SprockyError::new("bad_file", format!("{path}: {e}")))?;
                if doc.version > FORMAT_VERSION {
                    return Err(SprockyError::new("bad_file", format!("{path} is format version {}, newer than this build understands", doc.version)));
                }
                self.commit(doc.features)
            }
            Command::Save { path } => {
                let text = serde_json::to_string_pretty(&self.document()).expect("document serializes");
                std::fs::write(&path, text).map_err(|e| io_error(&path, e))
            }
            Command::Export { format, path, tolerance } => {
                let body = self.body().ok_or_else(no_body)?;
                let tolerance = tolerance.unwrap_or(0.01);
                if !tolerance.is_finite() || tolerance <= 0.0 {
                    return Err(SprockyError::new("invalid_tolerance", "tolerance must be above zero"));
                }
                let file = std::fs::File::create(&path).map_err(|e| io_error(&path, e))?;
                let mut out = std::io::BufWriter::new(file);
                match format {
                    ExportFormat::Stl => self.kernel.write_stl(body, tolerance, &mut out),
                    ExportFormat::Step => self.kernel.write_step(body, &mut out),
                }
                .map_err(|m| SprockyError::new("export_failed", m))
            }
            Command::Snapshot { path, view, size } => {
                let body = self.body().ok_or_else(no_body)?;
                let file = std::fs::File::create(&path).map_err(|e| io_error(&path, e))?;
                let mut out = std::io::BufWriter::new(file);
                self.kernel
                    .write_png(body, view.unwrap_or([1.0, 0.8, 1.0]), size.unwrap_or([800, 600]), &mut out)
                    .map_err(|m| SprockyError::new("snapshot_failed", m))
            }
        }
    }

    /// Solve a sketch's constraints before it is stored, so the saved points are exact.
    fn solve_sketch(&mut self, feature: &mut Feature) -> Result<(), SprockyError> {
        let FeatureKind::Sketch { geometry: Some(geometry), .. } = &mut feature.kind else { return Ok(()) };
        geometry.validate().map_err(|m| SprockyError::new("invalid_sketch", m).feature(&feature.id))?;
        let report = sketch::solve(geometry, None);
        if report.status == Status::OverDefined {
            return Err(SprockyError::new("sketch_over_defined", "the sketch's constraints contradict each other")
                .feature(&feature.id)
                .hint("remove or change the most recently added constraint or dimension"));
        }
        self.last_sketch = Some(report);
        Ok(())
    }

    /// Triangles and edges of the current body, for display.
    pub fn render_mesh(&self, tolerance: f64) -> Option<Result<RenderMesh, String>> {
        self.body().map(|b| self.kernel.tessellate(b, tolerance))
    }

    /// The body as it was just before feature `id` was applied: what that feature works on.
    pub fn render_mesh_before(&self, id: &str, tolerance: f64) -> Option<Result<RenderMesh, String>> {
        let index = self.features.iter().position(|f| f.id == id)?;
        let body = index.checked_sub(1).and_then(|i| self.cache.get(i)).and_then(|c| c.body.as_deref())?;
        Some(self.kernel.tessellate(body, tolerance))
    }

    /// A marker for "the model as it is now", to group or discard later changes.
    pub fn checkpoint(&self) -> usize {
        self.undo.len()
    }
    /// Make every change since `checkpoint` a single undo step.
    pub fn squash_undo(&mut self, checkpoint: usize) {
        if self.undo.len() > checkpoint + 1 {
            self.undo.truncate(checkpoint + 1);
        }
    }
    /// Throw away every change since `checkpoint`.
    pub fn rollback(&mut self, checkpoint: usize) -> Result<(), SprockyError> {
        if self.undo.len() > checkpoint {
            let features = self.undo[checkpoint].clone();
            self.rebuild(features)?;
            self.undo.truncate(checkpoint);
            self.redo.clear();
        }
        Ok(())
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Validate and rebuild `next`; on success it becomes the model and the old one goes on the undo stack.
    fn commit(&mut self, mut next: Vec<Feature>) -> Result<(), SprockyError> {
        validate(&mut next)?;
        let previous = self.features.clone();
        self.rebuild(next)?;
        self.undo.push(previous);
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        Ok(())
    }

    /// Recompute `next`, reusing every leading feature whose inputs are unchanged.
    /// Nothing in `self` is touched unless the whole rebuild succeeds.
    fn rebuild(&mut self, mut next: Vec<Feature>) -> Result<(), SprockyError> {
        let started = Instant::now();
        let mut cache: Vec<Cached<K::Solid>> = Vec::with_capacity(next.len());
        let mut stats = RebuildStats::default();
        let mut key = 0u64;
        let mut body: Option<Rc<K::Solid>> = None;

        for index in 0..next.len() {
            let chained = |feature: &Feature| {
                let mut hasher = DefaultHasher::new();
                key.hash(&mut hasher);
                serde_json::to_string(feature).expect("feature serializes").hash(&mut hasher);
                hasher.finish()
            };
            let mut this = chained(&next[index]);
            match self.cache.get(index) {
                Some(old) if old.key == this => {
                    body = old.body.clone();
                    stats.reused += 1;
                }
                _ => {
                    if !next[index].suppressed {
                        // What came before has changed: the edges and faces this refers to may have moved.
                        if let Some(found) = self.reattached(&next[index], body.as_deref()) {
                            next[index] = found;
                            this = chained(&next[index]);
                            stats.reattached += 1;
                        }
                        body = self.evaluate(&next[index], &next[..index], body).map_err(|e| e.feature(&next[index].id))?;
                    }
                    stats.recomputed += 1;
                }
            }
            key = this;
            cache.push(Cached { key, body: body.clone() });
        }

        // Splines, ellipses, sweeps and lofts make free-form faces, which need the careful measurement.
        let freeform = next.iter().any(|f| match &f.kind {
            FeatureKind::Sweep { .. } | FeatureKind::Loft { .. } => true,
            FeatureKind::Sketch { profiles, geometry, .. } => {
                let drawn = geometry.as_ref().is_some_and(|g| g.curves.iter().any(|c| matches!(c.kind, sketch::CurveKind::Spline { .. } | sketch::CurveKind::Ellipse { .. })));
                let wavy = |l: &crate::model::Loop| match l {
                    crate::model::Loop::Spline { .. } => true,
                    crate::model::Loop::Path { segments, .. } => segments.iter().any(|s| matches!(s, crate::model::Segment::Spline { .. })),
                    _ => false,
                };
                drawn || profiles.iter().any(|p| wavy(&p.outer) || p.holes.iter().any(wavy))
            }
            _ => false,
        });
        self.props = body.as_deref().map(|b| if freeform { self.kernel.measure(b) } else { self.kernel.props(b) });
        stats.micros = started.elapsed().as_micros() as u64;
        self.features = next;
        self.cache = cache;
        self.stats = stats;
        self.rebuilt = true;
        Ok(())
    }

    /// A fillet, chamfer or shell names its edges and faces by a point on each. When an
    /// earlier feature changes, those may move. Compare the body this feature was last
    /// built on with the one it is about to be built on, and follow them. `None` when
    /// nothing needed to move.
    fn reattached(&self, feature: &Feature, input: Option<&K::Solid>) -> Option<Feature> {
        let after = input?;
        let was_at = self.features.iter().position(|f| f.id == feature.id)?;
        let before = was_at.checked_sub(1).and_then(|i| self.cache.get(i)).and_then(|c| c.body.as_deref())?;
        let mut found = feature.clone();
        let (points, faces) = match &mut found.kind {
            FeatureKind::Fillet { edges, .. } | FeatureKind::Chamfer { edges, .. } => (edges, false),
            FeatureKind::Shell { open, .. } => (open, true),
            _ => return None,
        };
        let moved = self.kernel.reattach(before, after, points, faces);
        if moved == *points {
            return None;
        }
        *points = moved;
        Some(found)
    }

    fn evaluate(&self, feature: &Feature, earlier: &[Feature], body: Option<Rc<K::Solid>>) -> Result<Option<Rc<K::Solid>>, SprockyError> {
        // Patterns and mirrors repeat the solids an earlier feature made, moved to new places.
        if let FeatureKind::LinearPattern { feature: seed, .. } | FeatureKind::CircularPattern { feature: seed, .. } | FeatureKind::Mirror { feature: seed, .. } = &feature.kind {
            let index = earlier.iter().position(|f| &f.id == seed).expect("validated reference");
            if earlier[index].suppressed {
                return Err(SprockyError::new("suppressed_reference", format!("'{seed}' is suppressed")).hint("unsuppress it, or suppress this feature too"));
            }
            let Tools::Pieces(pieces, op) = self.tools(&earlier[index], &earlier[..index], &body)? else { unreachable!("validated as extrude or revolve") };
            let mut copies = Vec::new();
            let unit = |v: Vec3| scale(v, 1.0 / dot(v, v).sqrt());
            match &feature.kind {
                FeatureKind::LinearPattern { direction, spacing, count, .. } => {
                    for k in 1..*count {
                        copies.extend(pieces.iter().map(|p| self.kernel.translate(self.kernel.copy(p), scale(unit(*direction), spacing * k as f64))));
                    }
                }
                FeatureKind::CircularPattern { origin, axis, count, angle, .. } => {
                    // A full turn is shared out evenly; a part turn has a copy at each end.
                    let step = if *angle >= 360.0 - 1e-9 { 360.0 / *count as f64 } else { angle / (*count as f64 - 1.0) };
                    for k in 1..*count {
                        copies.extend(pieces.iter().map(|p| self.kernel.rotate(p, *origin, unit(*axis), (step * k as f64).to_radians())));
                    }
                }
                FeatureKind::Mirror { point, normal, .. } => copies.extend(pieces.iter().map(|p| self.kernel.mirror(p, *point, unit(*normal)))),
                _ => unreachable!(),
            }
            return self.combine(body, copies, op);
        }
        match self.tools(feature, earlier, &body)? {
            Tools::Unchanged => Ok(body),
            Tools::Body(solid) => Ok(Some(Rc::new(solid))),
            Tools::Pieces(pieces, op) => self.combine(body, pieces, op),
        }
    }

    /// What a feature contributes: nothing, a whole new body, or solids to add to or cut from the body.
    fn tools(&self, feature: &Feature, earlier: &[Feature], body: &Option<Rc<K::Solid>>) -> Result<Tools<K::Solid>, SprockyError> {
        let (sketch, extent, op, reverse) = match &feature.kind {
            FeatureKind::Sketch { .. } => return Ok(Tools::Unchanged), // sketches add no material
            FeatureKind::LinearPattern { .. } | FeatureKind::CircularPattern { .. } | FeatureKind::Mirror { .. } => unreachable!("handled by evaluate"),
            FeatureKind::Sweep { profile, path, op } => {
                let (frame, profiles, _) = self.sketch_profiles(profile, earlier)?;
                let source = earlier.iter().find(|f| &f.id == path).expect("validated reference");
                let FeatureKind::Sketch { plane, geometry, .. } = &source.kind else { unreachable!("validated as sketch") };
                let geometry = geometry.as_ref().ok_or_else(|| SprockyError::new("no_path", format!("sketch '{path}' has no drawn curves to follow")))?;
                let (start, segments, closed) = sketch::path(geometry).map_err(|m| SprockyError::new("no_path", format!("sketch '{path}': {m}")))?;
                let path_frame = plane.frame()?;
                let mut pieces = Vec::new();
                for p in &profiles {
                    pieces.push(self.kernel.sweep(&frame, p, &path_frame, start, &segments, closed).map_err(|m| SprockyError::new("sweep_failed", m).hint("the profile should sit at the start of the path, square to it, and be small enough for its bends"))?);
                }
                return Ok(Tools::Pieces(pieces, *op));
            }
            FeatureKind::Loft { sketches, ruled, op } => {
                let mut sections = Vec::new();
                for sketch in sketches {
                    let (frame, profiles, _) = self.sketch_profiles(sketch, earlier)?;
                    let [profile] = <[Profile; 1]>::try_from(profiles).map_err(|_| SprockyError::new("invalid_loft", format!("sketch '{sketch}' must hold exactly one outline")))?;
                    sections.push((frame, profile));
                }
                let solid = self.kernel.loft(&sections, *ruled).map_err(|m| SprockyError::new("loft_failed", m).hint("the sketches should be on different planes, in order along the shape"))?;
                return Ok(Tools::Pieces(vec![solid], *op));
            }
            FeatureKind::Extrude { sketch, extent, op, reverse } => (sketch, extent, op, reverse),
            FeatureKind::Revolve { sketch, axis, angle, op, reverse } => {
                let (frame, profiles, geometry) = self.sketch_profiles(sketch, earlier)?;
                let [a, b] = match (axis, geometry) {
                    (Some(axis), _) => *axis,
                    (None, Some(g)) => {
                        let lines: Vec<[Vec2; 2]> = g
                            .curves
                            .iter()
                            .filter(|c| c.construction)
                            .filter_map(|c| match c.kind {
                                sketch::CurveKind::Line { a, b } => Some([g.point(a)?, g.point(b)?]),
                                _ => None,
                            })
                            .collect();
                        match lines.as_slice() {
                            [one] => *one,
                            [] => return Err(SprockyError::new("no_axis", format!("sketch '{sketch}' has no centerline to turn about")).hint("draw one centerline in the sketch, or give 'axis' as two points")),
                            _ => return Err(SprockyError::new("no_axis", format!("sketch '{sketch}' has more than one centerline, so the axis is unclear")).hint("leave one centerline, or give 'axis' as two points")),
                        }
                    }
                    (None, None) => return Err(SprockyError::new("no_axis", "this sketch has no centerline").hint("give 'axis' as two points in sketch coordinates")),
                };
                let (origin, tip) = (frame.to_3d(a), frame.to_3d(b));
                let direction = [tip[0] - origin[0], tip[1] - origin[1], tip[2] - origin[2]];
                let turn = angle.to_radians() * if *reverse { -1.0 } else { 1.0 };
                let mut pieces = Vec::with_capacity(profiles.len());
                for profile in &profiles {
                    pieces.push(self.kernel.revolve(&frame, profile, origin, direction, turn).map_err(|m| SprockyError::new("revolve_failed", m).hint("the outline must be closed and must not cross the axis"))?);
                }
                return Ok(Tools::Pieces(pieces, *op));
            }
            FeatureKind::Hole { plane, centers, diameter, depth, counterbore, countersink, reverse } => {
                let current = body.as_deref().ok_or_else(no_body)?;
                let frame = plane.frame()?;
                let into = frame.normal.map(|n| if *reverse { n } else { -n });
                // Each hole is one outline (radius across, depth down) turned about its axis.
                let (min, max) = (self.kernel.props(current).bbox_min, self.kernel.props(current).bbox_max);
                let through = (0..3).map(|k| (max[k] - min[k]).powi(2)).sum::<f64>().sqrt() * 2.0 + 10.0;
                let (r, bottom) = (diameter / 2.0, depth.unwrap_or(through));
                let mut outline = vec![[0.0, 0.0]];
                if let Some(c) = counterbore {
                    outline.extend([[c.diameter / 2.0, 0.0], [c.diameter / 2.0, c.depth], [r, c.depth]]);
                } else if let Some(c) = countersink {
                    let cone = (c.diameter / 2.0 - r) / (c.angle.to_radians() / 2.0).tan();
                    if cone >= bottom {
                        return Err(SprockyError::new("invalid_hole", "the countersink is deeper than the hole").hint("make the hole deeper, or the countersink narrower"));
                    }
                    outline.extend([[c.diameter / 2.0, 0.0], [r, cone]]);
                } else {
                    outline.push([r, 0.0]);
                }
                outline.extend([[r, bottom], [0.0, bottom]]);
                let profile = Profile { outer: crate::model::Loop::Polygon { points: outline }, holes: vec![] };
                let mut pieces = Vec::with_capacity(centers.len());
                for centre in centers {
                    let origin = frame.to_3d(*centre);
                    let (x, y) = (frame.x, into);
                    let side = Frame { origin, x, y, normal: [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]] };
                    pieces.push(self.kernel.revolve(&side, &profile, origin, into, std::f64::consts::TAU).map_err(|m| SprockyError::new("hole_failed", m))?);
                }
                return Ok(Tools::Pieces(pieces, Op::Cut));
            }
            FeatureKind::Shell { thickness, open } => {
                let current = body.as_deref().ok_or_else(no_body)?;
                let result = self.kernel.shell(current, *thickness, open).map_err(|m| {
                    if m.starts_with("no face") {
                        SprockyError::new("face_not_found", m).hint("the face this refers to has moved or gone: pick it again")
                    } else {
                        SprockyError::new("shell_failed", format!("the kernel could not hollow the body ({m})")).hint("try thinner walls; they must be thinner than the smallest feature")
                    }
                })?;
                return Ok(Tools::Body(result));
            }
            FeatureKind::Fillet { edges, radius: size } | FeatureKind::Chamfer { edges, distance: size } => {
                let round = matches!(feature.kind, FeatureKind::Fillet { .. });
                let current = body.as_deref().ok_or_else(no_body)?;
                let result = self.kernel.blend(current, edges, *size, round).map_err(|m| {
                    if m.starts_with("no edge") {
                        SprockyError::new("edge_not_found", m).hint("the edge this refers to has moved or gone: pick the edges again")
                    } else {
                        SprockyError::new(if round { "fillet_failed" } else { "chamfer_failed" }, format!("the kernel could not build it ({m})")).hint("try a smaller size, or fewer edges at once")
                    }
                })?;
                return Ok(Tools::Body(result));
            }
        };
        let (frame, profiles, _) = self.sketch_profiles(sketch, earlier)?;
        let profiles = &profiles;
        let mut direction = if *reverse { scale(frame.normal, -1.0) } else { frame.normal };
        // For "up to": the plane to stop at, and the side of it to keep.
        let mut stop: Option<(Vec3, Vec3)> = None;

        // Where the tool starts (along `direction`, from the plane) and how long it is.
        let (start, length) = match extent {
            Extent::Blind { distance } => (0.0, *distance),
            Extent::Symmetric { distance } => (-distance / 2.0, *distance),
            Extent::UpTo { point, normal } => {
                let n = scale(*normal, 1.0 / dot(*normal, *normal).sqrt());
                let to_plane = dot([point[0] - frame.origin[0], point[1] - frame.origin[1], point[2] - frame.origin[2]], n);
                let slope = dot(frame.normal, n);
                if slope.abs() < 1e-6 {
                    return Err(SprockyError::new("no_effect", "that face is square to the sketch plane, so the extrusion never reaches it").hint("pick a face the sketch looks at"));
                }
                // Head toward the plane, whichever side of the sketch it is on.
                let reach = to_plane / slope;
                if reach.abs() < 1e-9 {
                    return Err(SprockyError::new("no_effect", "that face lies in the sketch plane, so there is nothing to extrude").hint("pick a face away from the sketch"));
                }
                direction = if reach < 0.0 { scale(frame.normal, -1.0) } else { frame.normal };
                stop = Some((*point, if dot(direction, n) > 0.0 { scale(n, -1.0) } else { n }));
                // Overshoot, then cut back to the plane: that also handles a tilted face.
                let spread = body.as_deref().map_or(0.0, |b| {
                    let p = self.kernel.props(b);
                    (0..3).map(|k| (p.bbox_max[k] - p.bbox_min[k]).powi(2)).sum::<f64>().sqrt()
                });
                (0.0, reach.abs() * 2.0 + spread + 10.0)
            }
            Extent::ThroughAll | Extent::ThroughAllBoth => {
                let current = body.as_deref().ok_or_else(no_body)?;
                let p = self.kernel.props(current);
                let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
                for corner in 0..8 {
                    let c: Vec3 = std::array::from_fn(|axis| if corner >> axis & 1 == 0 { p.bbox_min[axis] } else { p.bbox_max[axis] });
                    let along = dot([c[0] - frame.origin[0], c[1] - frame.origin[1], c[2] - frame.origin[2]], direction);
                    low = low.min(along);
                    high = high.max(along);
                }
                let margin = 1.0;
                if matches!(extent, Extent::ThroughAllBoth) {
                    (low - margin, high - low + 2.0 * margin)
                } else if high <= 1e-9 {
                    return Err(SprockyError::new("no_effect", "the body is entirely behind the sketch plane in this direction")
                        .hint("flip 'reverse', or use extent 'through_all_both'"));
                } else {
                    (0.0, high + margin)
                }
            }
        };

        // One solid per profile. Each is applied to the body in turn, so separate
        // profiles (two holes, say) never have to form a single tool solid.
        let mut pieces = Vec::with_capacity(profiles.len());
        for profile in profiles {
            let piece = self.kernel.extrude(&frame, profile, scale(direction, length)).map_err(|m| SprockyError::new("extrude_failed", m).hint("check that every loop is closed and does not cross itself"))?;
            let piece = if start != 0.0 { self.kernel.translate(piece, scale(direction, start)) } else { piece };
            pieces.push(match stop {
                Some((point, keep)) => self.kernel.trim(&piece, point, keep).map_err(|m| SprockyError::new("extrude_failed", format!("could not stop at the face ({m})")))?,
                None => piece,
            });
        }
        Ok(Tools::Pieces(pieces, *op))
    }

    /// The plane and closed outlines of sketch `id`, and its geometry if it was drawn with constraints.
    fn sketch_profiles<'a>(&self, id: &str, earlier: &'a [Feature]) -> Result<(Frame, Vec<Profile>, Option<&'a SketchGeometry>), SprockyError> {
        let source = earlier.iter().find(|f| f.id == id).expect("validated reference");
        if source.suppressed {
            return Err(SprockyError::new("suppressed_reference", format!("sketch '{id}' is suppressed")).hint("unsuppress the sketch, or suppress this feature too"));
        }
        let FeatureKind::Sketch { plane, profiles, geometry } = &source.kind else { unreachable!("validated as sketch") };
        let profiles = match geometry {
            Some(geometry) => sketch::profiles(geometry).map_err(|m| SprockyError::new("no_profile", format!("sketch '{id}': {m}")))?,
            None => profiles.clone(),
        };
        Ok((plane.frame()?, profiles, geometry.as_ref()))
    }

    /// Join the new solids to the body, or take them away from it, one at a time.
    fn combine(&self, body: Option<Rc<K::Solid>>, pieces: Vec<K::Solid>, op: Op) -> Result<Option<Rc<K::Solid>>, SprockyError> {
        let op = &op;
        if *op == Op::Intersect && pieces.len() > 1 {
            return Err(SprockyError::new("unsupported", "intersect takes a sketch with exactly one profile"));
        }

        let before = body.as_deref().map(|b| self.kernel.props(b).volume);
        let mut current: Option<Rc<K::Solid>> = body;
        for piece in pieces {
            let next = match (op, current.as_deref()) {
                (Op::Add, None) => piece,
                (Op::Add, Some(solid)) => self.kernel.boolean(solid, &piece, BoolOp::Union).map_err(|m| {
                    SprockyError::new("boolean_failed", m).hint("new material must touch or overlap the existing body (one body per part for now)")
                })?,
                (Op::Cut | Op::Intersect, None) => return Err(no_body().hint("add material first with op 'add'")),
                (Op::Cut | Op::Intersect, Some(solid)) => {
                    let bool_op = if *op == Op::Cut { BoolOp::Subtract } else { BoolOp::Intersect };
                    self.kernel
                        .boolean(solid, &piece, bool_op)
                        .map_err(|m| SprockyError::new("boolean_failed", m).hint("the result must be exactly one solid: a cut may not remove everything or split the body"))?
                }
            };
            current = Some(Rc::new(next));
        }
        let result = current.expect("validated: at least one profile");
        if let (Op::Cut | Op::Intersect, Some(before)) = (op, before) {
            let after = self.kernel.props(&result).volume;
            if (before - after).abs() <= before.abs() * 1e-9 {
                return Err(SprockyError::new("no_effect", "this feature removes no material").hint("check the sketch position, the extent, and 'reverse'"));
            }
        }
        Ok(Some(result))
    }
}

fn not_found(id: &str) -> SprockyError {
    SprockyError::new("not_found", format!("no feature named '{id}'")).hint("send {\"cmd\":\"state\"} to list the features")
}

fn no_body() -> SprockyError {
    SprockyError::new("no_body", "there is no solid body yet")
}

fn io_error(path: &str, e: std::io::Error) -> SprockyError {
    SprockyError::new("io_error", format!("{path}: {e}"))
}

/// What one feature contributes to the body.
enum Tools<S> {
    Unchanged,
    Body(S),
    Pieces(Vec<S>, Op),
}
