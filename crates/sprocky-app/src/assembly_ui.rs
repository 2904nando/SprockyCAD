//! An assembly open in a tab: its parts shown together, and the panel that
//! lists them and their mates. Mates are made by clicking a face or edge on
//! one part and then on another.

use crate::theme;
use eframe::egui::{self, Align, Layout, RichText};
use egui_phosphor::regular as icon;
use glam::Vec3;
use crate::app::{bar_button, bar_rule};
use sprocky_core::assembly::{self, Anchor, Assembly, Drive, Instance, Mate, MateKind, Place, Report, V3};
use sprocky_core::{Command, Engine, RenderMesh};
use sprocky_occt::OcctKernel;
use std::path::{Path, PathBuf};

/// A part's shape, read from its file.
struct Loaded {
    mesh: Option<RenderMesh>,
    error: Option<String>,
    /// The largest dimension, for setting new parts down beside the others.
    size: f64,
    /// Its extent in its own coordinates.
    extent: (V3, V3),
    /// What an agent is told about the part's shape: its extent, and the holes, shafts and flat faces it can be mated by.
    shape: serde_json::Value,
}

/// Something clicked on a part to mate with: where it is in that part's own coordinates.
#[derive(Clone)]
pub struct Pick {
    part: usize,
    place: Place,
    round: bool,
    label: String,
}

pub struct AssemblyDoc {
    pub assembly: Assembly,
    /// Where the part files are looked for.
    pub folder: PathBuf,
    loaded: Vec<Loaded>,
    pub report: Report,
    picks: Vec<Pick>,
    /// What was selected in the view last frame, to notice new clicks.
    seen: (Option<u32>, Vec<u32>),
    undo: Vec<Assembly>,
    /// For each part, the first edge number it has in the combined mesh.
    edge_start: Vec<u32>,
    /// How far apart the parts are shown, 0 (assembled) to 1. A way of looking at it: nothing is changed.
    pub explode: f32,
    /// Where the exploded view is on its way to, while it plays.
    explode_to: Option<f32>,
    /// The mechanism moved away from where it was saved: where the parts were, and how far the drive has gone.
    motion: Option<(Vec<Instance>, f64)>,
    playing: bool,
    /// Which way it is playing: 1 towards the end of its range, -1 back.
    going: f64,
    /// Why the mechanism stopped short, if it did.
    blocked: Option<String>,
    /// What the last check through the whole motion found.
    swept: Option<Vec<String>>,
    /// The parts are shown somewhere new since the view was last drawn.
    pose_changed: bool,
}

fn load(path: &Path) -> Loaded {
    let mut engine = Engine::new(OcctKernel);
    let opened = engine.apply(Command::Open { path: path.to_string_lossy().into_owned() });
    if let Some(e) = opened.error {
        return Loaded { mesh: None, error: Some(e.message), size: 20.0, extent: ([-10.0; 3], [10.0; 3]), shape: serde_json::Value::Null };
    }
    let extent = opened.state.body.as_ref().map_or(([-10.0; 3], [10.0; 3]), |b| (b.bbox_min, b.bbox_max));
    let size = opened.state.body.map_or(20.0, |b| (0..3).map(|k| b.bbox_max[k] - b.bbox_min[k]).fold(0.0, f64::max));
    match engine.render_mesh((size * 0.0015).clamp(0.01, 0.5)) {
        Some(Ok(mut mesh)) => {
            crate::outline::without_seams(&mut mesh);
            let features: Vec<String> = engine.features().iter().map(|f| format!("{} ({})", f.id, f.kind.type_name())).collect();
            let shape = describe(&mesh, features);
            Loaded { mesh: Some(mesh), error: None, size, extent, shape }
        }
        Some(Err(e)) => Loaded { mesh: None, error: Some(e), size, extent, shape: serde_json::Value::Null },
        None => Loaded { mesh: None, error: Some("this part has no solid body".into()), size, extent, shape: serde_json::Value::Null },
    }
}

/// A part's shape in the terms mates use: every hole and shaft as an axis, and its larger flat faces as planes, in the part's own coordinates.
fn describe(mesh: &RenderMesh, features: Vec<String>) -> serde_json::Value {
    use serde_json::json;
    let r = |v: f32| (v as f64 * 1000.0).round() / 1000.0;
    let p = |v: Vec3| json!([r(v.x), r(v.y), r(v.z)]);
    let (low, high) = mesh.positions.iter().fold((Vec3::MAX, Vec3::MIN), |(l, h), q| (l.min(Vec3::from(*q)), h.max(Vec3::from(*q))));
    // Round edges, gathered by the line they are centred on and their size: one entry per hole or shaft.
    let mut round: Vec<(Vec3, Vec3, f32, f32, f32)> = vec![]; // a point on the axis, its direction, radius, and how far along the axis it runs
    for pieces in crate::faces::EdgeMap::build(mesh).all() {
        if pieces.len() < 6 || pieces[0].0.distance(pieces[pieces.len() - 1].1) > 1e-3 {
            continue;
        }
        let (a, b, c) = (pieces[0].0, pieces[pieces.len() / 3].1, pieces[2 * pieces.len() / 3].1);
        let (ab, ac) = (b - a, c - a);
        let n = ab.cross(ac);
        let centre = a + (n.cross(ab) * ac.length_squared() + ac.cross(n) * ab.length_squared()) / (2.0 * n.length_squared().max(1e-12));
        let radius = centre.distance(a);
        if !pieces.iter().all(|q| (q.1.distance(centre) - radius).abs() < radius * 3e-3 + 1e-4) {
            continue;
        }
        let mut dir = n.normalize_or_zero();
        // One direction per line, whichever way the edge happened to run.
        if dir.x + dir.y * 1.0001 + dir.z * 1.0002 < 0.0 {
            dir = -dir;
        }
        match round.iter_mut().find(|(at, d, rad, ..)| d.dot(dir) > 0.999 && (*rad - radius).abs() < 1e-3 && (centre - *at).cross(*d).length() < 1e-3) {
            Some((at, d, _, from, to)) => {
                let along = (centre - *at).dot(*d);
                (*from, *to) = (from.min(along), to.max(along));
            }
            None => round.push((centre, dir, radius, 0.0, 0.0)),
        }
    }
    round.sort_by(|a, b| b.2.total_cmp(&a.2));
    let round_count = round.len();
    let axes: Vec<_> = round.iter().take(60).map(|(at, d, radius, from, to)| json!({"place": {"type": "axis", "at": p(*at + *d * *from), "direction": p(*d)}, "diameter": r(radius * 2.0), "length": r(to - from)})).collect();
    // Flat faces, largest first.
    let faces = crate::faces::FaceMap::build(mesh);
    let mut flat: Vec<(f32, Vec3, Vec3, Vec3)> = vec![]; // area, a point on it, its normal, its middle by area
    for (index, face) in faces.faces.iter().enumerate().filter(|(_, f)| f.normal != Vec3::ZERO) {
        let (mut area, mut centre) = (0.0, Vec3::ZERO);
        for (t, _) in faces.triangles.iter().zip(&faces.triangle_face).filter(|(_, f)| **f == index as u32) {
            let a = (t[1] - t[0]).cross(t[2] - t[0]).length() / 2.0;
            area += a;
            centre += (t[0] + t[1] + t[2]) / 3.0 * a;
        }
        if area > 1e-6 {
            // A point that is really on the face: the middle of its largest triangle would do, but the weighted middle may fall in a hole, so use a triangle's own middle.
            let on = faces.point_on(index as u32).map(|q| Vec3::new(q[0] as f32, q[1] as f32, q[2] as f32)).unwrap_or(centre / area);
            flat.push((area, on, face.normal, centre / area));
        }
    }
    flat.sort_by(|a, b| b.0.total_cmp(&a.0));
    let planes: Vec<_> = flat.iter().take(16).map(|(area, at, n, _)| json!({"place": {"type": "plane", "at": p(*at), "normal": p(*n)}, "area_mm2": r(*area)})).collect();
    // Equal holes spaced on a circle: a bolt pattern, the pins of a ring, the output holes of a disc.
    let mut patterns = vec![];
    let mut used = vec![false; round.len()];
    for i in 0..round.len() {
        if used[i] {
            continue;
        }
        let (_, dir, radius, ..) = round[i];
        let group: Vec<usize> = (i..round.len()).filter(|&k| !used[k] && round[k].1.dot(dir) > 0.999 && (round[k].2 - radius).abs() < 1e-3).collect();
        // The same hole seen at both ends counts once: keep one per line.
        let mut lines: Vec<Vec3> = vec![];
        for &k in &group {
            let flat = round[k].0 - dir * round[k].0.dot(dir);
            if !lines.iter().any(|l| l.distance(flat) < 1e-3) {
                lines.push(flat);
            }
        }
        if lines.len() >= 3 {
            let middle = lines.iter().copied().sum::<Vec3>() / lines.len() as f32;
            let reach = lines[0].distance(middle);
            if reach > 1e-3 && lines.iter().all(|l| (l.distance(middle) - reach).abs() < reach * 0.01 + 1e-3) {
                group.iter().for_each(|&k| used[k] = true);
                patterns.push(json!({"count": lines.len(), "hole_diameter": r(radius * 2.0), "on_circle_of_diameter": r(reach * 2.0), "circle_centre": p(middle), "direction": p(dir)}));
            }
        }
    }
    // The outline seen along the part's main axis: how far the edge reaches at each angle. Its peaks are the lobes of a cam or cycloidal disc, the teeth of a gear, the corners of a plate.
    let outline = flat.first().map(|(_, on, normal, centre)| {
        let n = *normal;
        // Measured from the middle of the largest face, which is where a disc's or gear's axis runs.
        let middle = *centre;
        let u = n.any_orthonormal_vector();
        let v = n.cross(u);
        let mut reach = vec![0.0f32; 720];
        for (a, b) in &mesh_edges(mesh) {
            if (*a - *on).dot(n).abs() > 0.05 || (*b - *on).dot(n).abs() > 0.05 {
                continue;
            }
            let steps = ((a.distance(*b) / 0.05).ceil() as usize).clamp(1, 200);
            for s in 0..=steps {
                let q = a.lerp(*b, s as f32 / steps as f32) - middle;
                let (x, y) = (q.dot(u), q.dot(v));
                let bin = (((y.atan2(x).to_degrees() + 360.0) % 360.0) * 2.0) as usize % 720;
                reach[bin] = reach[bin].max(x.hypot(y));
            }
        }
        // Fill angles no edge point fell on from their neighbours.
        for k in 0..720 {
            if reach[k] == 0.0 {
                reach[k] = reach[(k + 719) % 720].max(reach[(k + 1) % 720]);
            }
        }
        let (least, most) = reach.iter().fold((f32::MAX, 0.0f32), |(l, m), x| (l.min(*x), m.max(*x)));
        // A peak: higher than everything within a few degrees, and standing clear of the dips either side.
        let swing = most - least;
        let mut peaks = 0;
        // (A round edge drawn as short straight pieces wobbles by a fraction of a percent; that is not a lobe.)
        if swing > most * 0.02 {
            for k in 0..720 {
                let here = reach[k];
                let top = (1..=6).all(|d| reach[(k + d) % 720] <= here && reach[(k + 720 - d) % 720] < here);
                if top && here - least > swing * 0.5 {
                    peaks += 1;
                }
            }
        }
        json!({"seen_along": p(n), "peaks": peaks, "largest_diameter": r(most * 2.0), "smallest_diameter": r(least * 2.0), "measured_from": p(middle), "note": "seen square on to the largest flat face, measured from that face's middle; 0 peaks means round"})
    });
    json!({
        "extent": {"min": p(low), "max": p(high)},
        "features": features,
        "hole_patterns": patterns,
        "outline": outline,
        "holes_and_shafts": axes,
        "more_round_edges_not_listed": round_count.saturating_sub(60),
        "flat_faces_largest_first": planes,
    })
}

fn mesh_edges(mesh: &RenderMesh) -> Vec<(Vec3, Vec3)> {
    crate::faces::EdgeMap::build(mesh).all().into_iter().flatten().collect()
}

/// Everything about a saved part, for an agent that needs to understand it.
pub fn inspect(path: &Path) -> Result<serde_json::Value, String> {
    let mut engine = Engine::new(OcctKernel);
    let opened = engine.apply(Command::Open { path: path.to_string_lossy().into_owned() });
    if let Some(e) = opened.error {
        return Err(e.message);
    }
    let loaded = load(path);
    Ok(serde_json::json!({
        "features_in_full": engine.features(),
        "body": opened.state.body,
        "shape": loaded.shape,
        "note": "All coordinates are the part's own. `features_in_full` is how it was built; `shape` is what resulted.",
    }))
}

/// Pairs of parts whose material overlaps where the assembly has put them: for each, how much of the first's surface lies inside the second.
fn collisions(parts: &[Instance], loaded: &[Loaded]) -> Vec<serde_json::Value> {
    let placed: Vec<Option<(Vec<[Vec3; 3]>, Vec<Vec3>, Vec3, Vec3)>> = parts
        .iter()
        .zip(loaded)
        .map(|(part, l)| {
            let mesh = l.mesh.as_ref()?;
            let at = |i: u32| Vec3::from(part.point(mesh.positions[i as usize].map(|v| v as f64)).map(|v| v as f32));
            let triangles: Vec<[Vec3; 3]> = mesh.indices.chunks_exact(3).map(|t| [at(t[0]), at(t[1]), at(t[2])]).collect();
            let normals: Vec<Vec3> = mesh.indices.chunks_exact(3).map(|t| Vec3::from(part.direction(mesh.normals[t[0] as usize].map(|v| v as f64)).map(|v| v as f32))).collect();
            let (low, high) = triangles.iter().flatten().fold((Vec3::MAX, Vec3::MIN), |(l, h), q| (l.min(*q), h.max(*q)));
            Some((triangles, normals, low, high))
        })
        .collect();
    let mut found = vec![];
    for a in 0..placed.len() {
        for b in 0..placed.len() {
            let (Some((ta, na, la, ha)), Some((tb, _, lb, hb))) = (&placed[a], &placed[b]) else { continue };
            if a == b || la.cmpgt(*hb).any() || lb.cmpgt(*ha).any() {
                continue;
            }
            // Sample the first part's surface, stepping a little into its own material so that faces merely touching do not count.
            let every = (ta.len() / 400).max(1);
            let (mut inside, mut tried) = (0, 0);
            for (t, n) in ta.iter().zip(na).step_by(every) {
                let q = (t[0] + t[1] + t[2]) / 3.0 - n.normalize_or_zero() * 0.15;
                if q.cmplt(*lb).any() || q.cmpgt(*hb).any() {
                    tried += 1;
                    continue;
                }
                tried += 1;
                if crate::ghost::inside(q, tb) {
                    inside += 1;
                }
            }
            if inside > 0 && a < b || inside > 0 && placed[b].as_ref().is_some_and(|_| !found.iter().any(|f: &serde_json::Value| f["parts"][0] == parts[b].id && f["parts"][1] == parts[a].id)) {
                found.push(serde_json::json!({"parts": [parts[a].id, parts[b].id], "share_of_first_parts_surface_inside_the_second": format!("{:.0}%", inside as f32 / tried.max(1) as f32 * 100.0)}));
            }
        }
    }
    found
}

/// One colour per part in pictures for agents, and their names.
const TINTS: [([f32; 3], &str); 8] = [([0.36, 0.55, 0.86], "blue"), ([0.93, 0.56, 0.22], "orange"), ([0.33, 0.70, 0.42], "green"), ([0.84, 0.33, 0.33], "red"), ([0.62, 0.45, 0.80], "purple"), ([0.25, 0.71, 0.74], "teal"), ([0.85, 0.75, 0.25], "yellow"), ([0.60, 0.60, 0.64], "grey")];

fn conjugate(q: assembly::Quat) -> assembly::Quat {
    [q[0], -q[1], -q[2], -q[3]]
}

/// A point in the assembly, in a part's own coordinates.
fn to_local(instance: &Instance, at: V3) -> V3 {
    assembly::rotate(conjugate(instance.rotation), [at[0] - instance.position[0], at[1] - instance.position[1], at[2] - instance.position[2]])
}

fn v3(v: Vec3) -> V3 {
    [v.x as f64, v.y as f64, v.z as f64]
}

/// The kinds of mate that make sense between two picks, best guess first.
fn offers(a: &Pick, b: &Pick) -> Vec<(&'static str, MateKind)> {
    // A corner joins anything by lying on it, or by a distance from it.
    match (&a.place, &b.place) {
        (Place::Point { .. }, Place::Point { .. }) => return vec![("Corner on corner", MateKind::Coincident { flip: false }), ("Distance apart", MateKind::Distance { value: 10.0 })],
        (Place::Point { .. }, Place::Axis { .. }) | (Place::Axis { .. }, Place::Point { .. }) => return vec![("Corner on the edge", MateKind::Coincident { flip: false })],
        (Place::Point { .. }, Place::Plane { .. }) | (Place::Plane { .. }, Place::Point { .. }) => return vec![("Corner on the face", MateKind::Coincident { flip: false }), ("Distance apart", MateKind::Distance { value: 10.0 })],
        _ => {}
    }
    let flat = |p: &Pick| matches!(p.place, Place::Plane { .. });
    match (flat(a), flat(b)) {
        (true, true) => vec![
            ("Face to face", MateKind::Coincident { flip: false }),
            ("Flush", MateKind::Coincident { flip: true }),
            ("Distance apart", MateKind::Distance { value: 10.0 }),
            ("Parallel", MateKind::Parallel),
            ("Perpendicular", MateKind::Perpendicular),
            ("Angle", MateKind::Angle { value: 45.0 }),
        ],
        (false, false) => {
            let mut all = vec![("Concentric", MateKind::Concentric), ("Parallel", MateKind::Parallel), ("Perpendicular", MateKind::Perpendicular), ("Distance apart", MateKind::Distance { value: 10.0 }), ("Angle", MateKind::Angle { value: 45.0 }), ("Gear: turn together", MateKind::Gear { ratio: -1.0 }), ("Screw: turn to slide", MateKind::Screw { lead: 2.0 })];
            if !(a.round || b.round) {
                // Two straight edges: "edge on edge" reads better than "concentric", and is the same thing.
                all[0].0 = "Edge on edge";
            }
            all
        }
        _ => vec![("Edge in the face", MateKind::Coincident { flip: false }), ("Parallel", MateKind::Parallel), ("Perpendicular", MateKind::Perpendicular), ("Distance apart", MateKind::Distance { value: 10.0 })],
    }
}

impl AssemblyDoc {
    pub fn new(folder: PathBuf) -> Self {
        Self { explode: 0.0, explode_to: None, motion: None, playing: false, going: 1.0, blocked: None, swept: None, pose_changed: false, assembly: Assembly::default(), folder, loaded: vec![], report: Report { solved: true, freedom: 0, unmet: vec![], invalid: vec![] }, picks: vec![], seen: (None, vec![]), undo: vec![], edge_start: vec![] }
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let assembly: Assembly = serde_json::from_str(&text).map_err(|e| format!("this is not an assembly file ({e})"))?;
        let mut doc = Self::new(path.parent().map(Path::to_path_buf).unwrap_or_default());
        doc.loaded = assembly.parts.iter().map(|p| load(&doc.folder.join(&p.file))).collect();
        doc.assembly = assembly;
        doc.solve();
        Ok(doc)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        // Saved where the motion starts, wherever it has been played to.
        let mut resting = self.assembly.clone();
        if let Some((rest, _)) = &self.motion {
            resting.parts = rest.clone();
        }
        std::fs::write(path, serde_json::to_string_pretty(&resting).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    }

    // --- looking at it apart, and in motion -------------------------------------

    /// The parts where they are shown: where the mates and the motion put them, pulled apart by the exploded view.
    fn shown(&self) -> Vec<Instance> {
        let mut parts = self.assembly.parts.clone();
        if self.explode > 0.0 {
            let boxes: Vec<(V3, V3)> = self.loaded.iter().map(|l| l.extent).collect();
            for (part, by) in parts.iter_mut().zip(assembly::exploded(&self.assembly, &boxes, self.explode as f64)) {
                part.position = [part.position[0] + by[0], part.position[1] + by[1], part.position[2] + by[2]];
            }
        }
        parts
    }

    /// Put the mechanism back where it was saved. Changes are made from there.
    pub fn settle_down(&mut self) {
        if let Some((rest, _)) = self.motion.take() {
            self.assembly.parts = rest;
            self.pose_changed = true;
        }
        self.playing = false;
        self.blocked = None;
    }

    fn before_change(&mut self) {
        self.settle_down();
        self.swept = None;
        self.undo.push(self.assembly.clone());
    }

    /// How far the drive has gone from where the parts were saved.
    pub fn driven(&self) -> f64 {
        self.motion.as_ref().map_or(0.0, |m| m.1)
    }

    /// Move the mechanism so its drive is at `value` (degrees or mm from where it was saved). Returns how far it got.
    pub fn move_to(&mut self, value: f64) -> f64 {
        let Some(drive) = self.assembly.drive else { return 0.0 };
        let at = self.driven();
        if (value - at).abs() < 1e-9 {
            return at;
        }
        let rest = self.motion.take().map_or_else(|| self.assembly.parts.clone(), |m| m.0);
        let moved = assembly::advance(&mut self.assembly, &drive, value - at);
        self.blocked = moved.blocked;
        self.motion = Some((rest, at + moved.reached));
        self.pose_changed = true;
        at + moved.reached
    }

    /// Whether the view is in motion and wants drawing again soon.
    pub fn animating(&self) -> bool {
        self.playing || self.explode_to.is_some()
    }

    /// Carry what is playing on by `dt` seconds. Returns whether the parts are now shown somewhere new.
    pub fn tick(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.0, 0.1);
        if let Some(target) = self.explode_to {
            let step = dt / 1.2;
            self.explode = if (target - self.explode).abs() <= step { target } else { self.explode + step * (target - self.explode).signum() };
            if self.explode == target {
                self.explode_to = None;
            }
            self.pose_changed = true;
        }
        if let (true, Some(drive)) = (self.playing, self.assembly.drive) {
            let (low, high) = (drive.from.min(drive.to), drive.from.max(drive.to));
            let range = high - low;
            if range < 1e-9 {
                self.playing = false;
            } else {
                // The whole range in a few seconds, whatever its size.
                let seconds = (range / if drive.slide { 40.0 } else { 120.0 }).clamp(2.0, 10.0);
                let at = self.driven();
                let mut want = at + self.going * range / seconds * dt as f64;
                let whole_turns = !drive.slide && (range / 360.0).fract().abs() < 1e-9;
                let mut turn_back = false;
                if want > high || want < low {
                    if whole_turns && self.going > 0.0 && (drive.from - low).abs() < 1e-9 {
                        // Round and round: one more turn puts everything back where it started, so begin again from there.
                        self.settle_down();
                        self.playing = true;
                        want = low + (want - high);
                        self.move_to(low);
                    } else {
                        want = want.clamp(low, high);
                        turn_back = true;
                    }
                }
                let got = self.move_to(want);
                if let Some(why) = self.blocked.take() {
                    // Where the mechanism binds is the end of its travel: go back. If it cannot move at all, stop and say why.
                    if (got - at).abs() < 1e-9 {
                        self.playing = false;
                        self.blocked = Some(why);
                    }
                    turn_back = true;
                }
                if turn_back {
                    self.going = -self.going;
                }
                self.pose_changed = true;
            }
        }
        std::mem::take(&mut self.pose_changed)
    }

    /// Start the mechanism playing through its range.
    pub fn play(&mut self) {
        self.playing = self.assembly.drive.is_some();
        self.going = 1.0;
    }

    /// Open the exploded view out, or close it, smoothly.
    pub fn play_explode(&mut self) {
        self.explode_to = Some(if self.explode > 0.5 { 0.0 } else { 1.0 });
    }

    /// Run the mechanism through its whole range and say which parts run into each other, and where.
    pub fn sweep(&mut self, steps: usize) -> serde_json::Value {
        use serde_json::json;
        let Some(drive) = self.assembly.drive else { return json!({"error": "There is no drive: say which part moves with `drive` first."}) };
        self.settle_down();
        let steps = steps.clamp(2, 720);
        // For each pair of parts: the positions at which they overlap.
        let mut hits: Vec<((String, String), Vec<f64>)> = vec![];
        let mut checked = vec![];
        let mut blocked = None;
        for k in 0..=steps {
            let want = drive.from + (drive.to - drive.from) * k as f64 / steps as f64;
            let got = self.move_to(want);
            if let Some(why) = self.blocked.take() {
                blocked = Some(json!({"at": (got * 100.0).round() / 100.0, "why": why}));
                break;
            }
            checked.push(got);
            for found in collisions(&self.assembly.parts, &self.loaded) {
                let pair = (found["parts"][0].as_str().unwrap_or_default().to_string(), found["parts"][1].as_str().unwrap_or_default().to_string());
                match hits.iter_mut().find(|h| h.0 == pair || (h.0 .1 == pair.0 && h.0 .0 == pair.1)) {
                    Some(hit) => hit.1.push(got),
                    None => hits.push((pair, vec![got])),
                }
            }
        }
        self.settle_down();
        let unit = if drive.slide { "mm" } else { "°" };
        let round = |v: f64| (v * 10.0).round() / 10.0;
        let collisions: Vec<serde_json::Value> = hits
            .iter()
            .map(|((a, b), at)| {
                let throughout = at.len() == checked.len();
                json!({"parts": [a, b], "throughout": throughout, "first_at": round(at[0]), "last_at": round(at[at.len() - 1]), "positions_overlapping": at.len()})
            })
            .collect();
        self.swept = Some(if hits.is_empty() && blocked.is_none() {
            vec![format!("{}  Nothing collides from {}{unit} to {}{unit}.", icon::CHECK_CIRCLE, round(drive.from), round(drive.to))]
        } else {
            hits.iter()
                .map(|((a, b), at)| if at.len() == checked.len() { format!("{}  {a} and {b} overlap the whole way.", icon::WARNING) } else { format!("{}  {a} and {b} collide from {}{unit} to {}{unit}.", icon::WARNING, round(at[0]), round(at[at.len() - 1])) })
                .chain(blocked.iter().map(|b| format!("{}  It binds at {}{unit}: {}.", icon::WARNING, b["at"], b["why"].as_str().unwrap_or_default())))
                .collect()
        });
        json!({"positions_checked": checked.len(), "from": drive.from, "to": drive.to, "unit": unit, "collisions": collisions, "binds": blocked, "note": "Overlap is sampled at each position; contact shallower than 0.15 mm is ignored, so parts that merely touch or roll on each other do not count."})
    }

    /// Make the thing picked (a round or straight edge) the axis its part is driven about or along.
    fn drive_from_pick(&mut self, slide: bool) {
        let Some(Pick { part, place: Place::Axis { at, direction }, .. }) = self.picks.first().cloned() else { return };
        self.before_change();
        self.assembly.drive = Some(Drive { part, at, direction, slide, from: 0.0, to: if slide { 20.0 } else { 360.0 } });
        self.picks.clear();
        self.going = 1.0;
    }

    /// A part file was saved: read it again wherever this assembly uses it. Returns whether it does.
    /// A file of the project was renamed or moved: name the parts by where they now are. `own` is this assembly's
    /// own file, if it has one. Returns whether anything here changed.
    pub fn file_renamed(&mut self, own: Option<&Path>, from: &Path, to: &Path) -> bool {
        let tidy = crate::project::tidy;
        // If it is this assembly that moved, its parts are named from its new folder.
        let folder = if own.is_some_and(|own| tidy(own) == tidy(to)) { to.parent().map(Path::to_path_buf).unwrap_or_default() } else { self.folder.clone() };
        let mut changed = folder != self.folder;
        for part in &mut self.assembly.parts {
            let target = tidy(&self.folder.join(&part.file));
            let target = if target == tidy(from) { to.to_path_buf() } else { target };
            let now = crate::project::relative(&folder, &target);
            if now != part.file {
                part.file = now;
                changed = true;
            }
        }
        self.folder = folder;
        changed
    }

    pub fn part_saved(&mut self, file: &Path) -> bool {
        let mut used = false;
        for (part, loaded) in self.assembly.parts.iter().zip(&mut self.loaded) {
            if self.folder.join(&part.file) == file {
                *loaded = load(file);
                used = true;
            }
        }
        if used {
            self.settle_down();
            self.report = assembly::solve(&mut self.assembly);
        }
        used
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn undo(&mut self) {
        if let Some(before) = self.undo.pop() {
            self.settle_down();
            self.swept = None;
            if before.parts.len() != self.assembly.parts.len() || before.parts.iter().zip(&self.assembly.parts).any(|(a, b)| a.file != b.file) {
                self.loaded = before.parts.iter().map(|p| load(&self.folder.join(&p.file))).collect();
            }
            self.assembly = before;
            self.picks.clear();
            self.solve();
        }
    }

    fn solve(&mut self) {
        self.report = assembly::solve(&mut self.assembly);
    }

    /// Put a part file into the assembly, set down beside what is already there.
    pub fn add_part(&mut self, file: &Path) {
        self.before_change();
        // An assembly started with no folder takes its first part's: that is where it will be saved.
        if self.folder.as_os_str().is_empty() {
            self.folder = file.parent().map(Path::to_path_buf).unwrap_or_default();
        }
        let loaded = load(file);
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let base = name.trim_end_matches(".json").trim_end_matches(".sprocky").to_string();
        let count = self.assembly.parts.iter().filter(|p| p.file == name || p.id.starts_with(&base)).count();
        let id = if count == 0 { base } else { format!("{base} {}", count + 1) };
        let beside: f64 = self.loaded.iter().map(|l| l.size * 1.25).sum();
        // A file outside the folder is named by its full path; one inside, by its name, so the folder can move.
        let stored = if file.parent() == Some(self.folder.as_path()) { name } else { file.to_string_lossy().into_owned() };
        self.assembly.parts.push(Instance { id, file: stored, fixed: self.assembly.parts.is_empty(), position: [beside, 0.0, 0.0], rotation: [1.0, 0.0, 0.0, 0.0] });
        self.loaded.push(loaded);
        self.solve();
    }

    fn remove_part(&mut self, index: usize) {
        self.before_change();
        self.assembly.parts.remove(index);
        self.loaded.remove(index);
        self.assembly.mates.retain(|m| m.a.part != index && m.b.part != index);
        if index < self.assembly.explode.len() {
            self.assembly.explode.remove(index);
        }
        match &mut self.assembly.drive {
            Some(drive) if drive.part == index => self.assembly.drive = None,
            Some(drive) if drive.part > index => drive.part -= 1,
            _ => {}
        }
        for mate in &mut self.assembly.mates {
            for anchor in [&mut mate.a, &mut mate.b] {
                if anchor.part > index {
                    anchor.part -= 1;
                }
            }
        }
        self.picks.clear();
        self.solve();
    }

    /// Every part where the assembly puts it, as one mesh, and which part each triangle belongs to.
    pub fn merged(&mut self) -> (Option<RenderMesh>, Vec<u32>) {
        let mut all = RenderMesh { positions: vec![], normals: vec![], indices: vec![], triangle_faces: vec![], edges: vec![], edge_ids: vec![] };
        let mut owner = vec![];
        self.edge_start.clear();
        let mut next_edge = 0u32;
        let shown = self.shown();
        for (k, (part, loaded)) in shown.iter().zip(&self.loaded).enumerate() {
            self.edge_start.push(next_edge);
            let Some(mesh) = &loaded.mesh else { continue };
            let place = |p: &[f32; 3]| part.point([p[0] as f64, p[1] as f64, p[2] as f64]).map(|v| v as f32);
            let first = all.positions.len() as u32;
            all.positions.extend(mesh.positions.iter().map(place));
            all.normals.extend(mesh.normals.iter().map(|n| part.direction([n[0] as f64, n[1] as f64, n[2] as f64]).map(|v| v as f32)));
            all.indices.extend(mesh.indices.iter().map(|i| i + first));
            all.triangle_faces.extend(&mesh.triangle_faces);
            owner.extend(std::iter::repeat_n(k as u32, mesh.indices.len() / 3));
            all.edges.extend(mesh.edges.iter().map(place));
            all.edge_ids.extend(mesh.edge_ids.iter().map(|e| e + next_edge));
            next_edge += mesh.edge_ids.iter().max().map_or(0, |m| m + 1);
        }
        self.edge_start.push(next_edge);
        ((!all.indices.is_empty()).then_some(all), owner)
    }

    fn part_of_edge(&self, edge: u32) -> Option<usize> {
        self.edge_start.windows(2).position(|w| edge >= w[0] && edge < w[1])
    }

    fn pick(&mut self, part: usize, at: V3, direction: V3, flat: bool, round: bool) {
        let shown = self.shown();
        let Some(instance) = shown.get(part) else { return };
        // From where it is shown back to the part's own coordinates.
        let at = to_local(instance, at);
        let direction = assembly::rotate(conjugate(instance.rotation), direction);
        let (place, what) = if flat { (Place::Plane { at, normal: direction }, "a face") } else { (Place::Axis { at, direction }, if round { "a round edge" } else { "an edge" }) };
        let pick = Pick { part, place, round, label: format!("{what} of {}", instance.id) };
        match self.picks.as_slice() {
            // A second click on the same part replaces the first; a third starts over.
            [one] if one.part != part => self.picks.push(pick),
            _ => self.picks = vec![pick],
        }
    }

    /// A corner of a part was clicked: it stands for that point.
    pub fn pick_corner(&mut self, edge: u32, at: Vec3) {
        let Some(part) = self.part_of_edge(edge) else { return };
        let shown = self.shown();
        let Some(instance) = shown.get(part) else { return };
        let pick = Pick { part, place: Place::Point { at: to_local(instance, v3(at)) }, round: false, label: format!("a corner of {}", instance.id) };
        match self.picks.as_slice() {
            [one] if one.part != part => self.picks.push(pick),
            _ => self.picks = vec![pick],
        }
    }

    /// Where the corners picked for a mate are shown, to mark them in the view.
    pub fn picked_corners(&self) -> Vec<Vec3> {
        let shown = self.shown();
        self.picks.iter().filter_map(|p| if let Place::Point { at } = p.place { shown.get(p.part).map(|i| i.point(at)) } else { None }).map(|p| Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32)).collect()
    }

    /// Whether a part can be taken hold of and moved: any part while the assembly is shown apart, otherwise one that is not fixed.
    pub fn can_drag(&self, part: usize) -> bool {
        let anchored = self.assembly.parts.iter().any(|p| p.fixed);
        self.assembly.parts.get(part).is_some_and(|p| self.explode > 0.0 || !(p.fixed || (!anchored && part == 0)))
    }

    /// Take hold of a part at a point in the view. Returns that point in the part's own coordinates, to drag it by.
    pub fn drag_start(&mut self, part: usize, at: Vec3) -> Option<V3> {
        if !self.can_drag(part) {
            return None;
        }
        // One step back undoes the whole drag.
        self.before_change();
        self.shown().get(part).map(|instance| to_local(instance, v3(at)))
    }

    /// Pull the part held at `grab` towards `target`. Assembled, it moves as far as its mates allow and what is
    /// mated to it follows. Shown apart, only where it is shown apart changes.
    pub fn drag_to(&mut self, part: usize, grab: V3, target: Vec3) {
        if self.explode > 0.0 {
            let Some(now) = self.shown().get(part).map(|i| i.point(grab)) else { return };
            if self.assembly.explode.len() != self.assembly.parts.len() {
                self.assembly.explode = vec![[0.0; 3]; self.assembly.parts.len()];
            }
            let by = self.explode as f64;
            let nudge = &mut self.assembly.explode[part];
            *nudge = [nudge[0] + (target.x as f64 - now[0]) / by, nudge[1] + (target.y as f64 - now[1]) / by, nudge[2] + (target.z as f64 - now[2]) / by];
        } else if assembly::drag(&mut self.assembly, part, grab, v3(target)) {
            self.report = assembly::solve(&mut self.assembly);
        }
        self.pose_changed = true;
    }

    /// Which part each colour belongs to, for the list beside the view.
    pub fn tint(index: usize) -> egui::Color32 {
        let c = TINTS[index % TINTS.len()].0;
        egui::Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8)
    }

    /// Notice what was just clicked in the view. `owner` says which part each flat face belongs to.
    pub fn follow_selection(&mut self, faces: &crate::faces::FaceMap, edges: &crate::faces::EdgeMap, face: Option<u32>, selected_edges: &[u32]) {
        if let Some(f) = face.filter(|f| Some(*f) != self.seen.0) {
            if let (Some(shape), Some(at), Some(part)) = (faces.faces.get(f as usize), faces.point_on(f), faces.face_group.get(f as usize)) {
                self.pick(*part as usize, at, v3(shape.normal), true, false);
            }
        }
        let fresh: Vec<u32> = selected_edges.iter().copied().filter(|e| !self.seen.1.contains(e)).collect();
        for edge in &fresh {
            let Some(part) = self.part_of_edge(*edge) else { continue };
            let pieces: Vec<(Vec3, Vec3)> = edges.lines(*edge).collect();
            match pieces.as_slice() {
                [] => {}
                [(a, b)] => self.pick(part, v3((*a + *b) * 0.5), v3((*b - *a).normalize_or_zero()), false, false),
                _ if pieces.len() >= 4 => {
                    // A round edge stands for its centre line.
                    let (a, b, c) = (pieces[0].0, pieces[pieces.len() / 3].1, pieces[2 * pieces.len() / 3].1);
                    let (ab, ac) = (b - a, c - a);
                    let n = ab.cross(ac);
                    let centre = a + (n.cross(ab) * ac.length_squared() + ac.cross(n) * ab.length_squared()) / (2.0 * n.length_squared().max(1e-12));
                    let radius = centre.distance(a);
                    if pieces.iter().all(|p| (p.1.distance(centre) - radius).abs() < radius * 3e-3 + 1e-4) {
                        self.pick(part, v3(centre), v3(n.normalize_or_zero()), false, true);
                    }
                }
                _ => {}
            }
        }
        self.seen = (face, selected_edges.to_vec());
    }

    /// What an agent asked for: parts to add, mates to add or remove. Returns the assembly as it then stands.
    /// If any of it cannot be done, nothing is changed.
    pub fn agent(&mut self, args: &serde_json::Value) -> Result<serde_json::Value, String> {
        use serde_json::{json, Value};
        let changes = ["add_parts", "mates", "remove_mates", "drive", "move_to", "sweep"].iter().any(|k| !args[*k].is_null()) || args.as_object().is_some_and(|o| o.contains_key("drive"));
        if changes {
            // Changes are made from where the mechanism was saved, not from wherever it has been played to.
            self.settle_down();
        }
        let (before, loaded) = (self.assembly.clone(), self.loaded.len());
        let mut work = || -> Result<(), String> {
            for name in args["add_parts"].as_array().into_iter().flatten() {
                let name = name.as_str().ok_or("`add_parts` is a list of part names")?;
                let file = if name.ends_with(".json") { name.to_string() } else { format!("{name}.sprocky.json") };
                let path = self.folder.join(&file);
                if !path.exists() {
                    return Err(format!("There is no saved part “{name}” in the project folder. Save it first with `save_part`."));
                }
                self.add_part(&path);
                if let Some(why) = self.loaded.last().and_then(|l| l.error.clone()) {
                    return Err(format!("“{name}” could not be used: {why}"));
                }
            }
            if let Some(gone) = args["remove_mates"].as_array() {
                self.assembly.mates.retain(|m| !gone.iter().any(|g| g.as_str() == Some(m.id.as_str())));
            }
            for mate in args["mates"].as_array().into_iter().flatten() {
                let mut mate = mate.clone();
                for side in ["a", "b"] {
                    // A part may be named instead of numbered.
                    if let Some(name) = mate[side]["part"].as_str() {
                        let index = self.assembly.parts.iter().position(|p| p.id.eq_ignore_ascii_case(name)).ok_or_else(|| format!("There is no part “{name}” in the assembly. Its parts are: {}.", self.assembly.parts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join(", ")))?;
                        mate[side]["part"] = json!(index);
                    }
                }
                if mate["id"].is_null() {
                    mate["id"] = json!(format!("{} {}", mate["type"].as_str().unwrap_or("mate"), self.assembly.mates.len() + 1));
                }
                let mate: Mate = serde_json::from_value(mate).map_err(|e| format!("A mate is not in the right form ({e}). Each needs `type`, and `a` and `b` as {{\"part\": name, \"place\": {{\"type\": \"axis\"|\"plane\"|\"point\", ...}}}}."))?;
                self.assembly.mates.push(mate);
            }
            if args.as_object().is_some_and(|o| o.contains_key("drive")) {
                let mut drive = args["drive"].clone();
                if drive.is_null() {
                    self.assembly.drive = None;
                } else {
                    if let Some(name) = drive["part"].as_str() {
                        let index = self.assembly.parts.iter().position(|p| p.id.eq_ignore_ascii_case(name)).ok_or_else(|| format!("There is no part “{name}” in the assembly to drive."))?;
                        drive["part"] = json!(index);
                    }
                    // The axis may be given as a place, the way mates give theirs.
                    for key in ["at", "direction"] {
                        if drive[key].is_null() && !drive["axis"][key].is_null() {
                            drive[key] = drive["axis"][key].clone();
                        }
                    }
                    let drive: Drive = serde_json::from_value(drive).map_err(|e| format!("The drive is not in the right form ({e}). It needs {{\"part\": name, \"at\": [x,y,z], \"direction\": [x,y,z]}} in the part's own coordinates, and optionally \"slide\": true, \"from\" and \"to\"."))?;
                    if self.assembly.parts.get(drive.part).is_none() {
                        return Err("The drive names a part that is not in the assembly.".into());
                    }
                    self.assembly.drive = Some(drive);
                }
            }
            Ok::<(), String>(())
        };
        if let Err(why) = work() {
            self.assembly = before;
            self.loaded.truncate(loaded);
            return Err(why);
        }
        if self.assembly != before {
            self.undo.push(before);
        }
        if changes {
            self.solve();
            self.picks.clear();
            self.swept = None;
        }
        if let Some(apart) = args["explode"].as_f64() {
            self.explode = apart.clamp(0.0, 1.0) as f32;
            self.explode_to = None;
            self.pose_changed = true;
        }
        // The whole motion checked for collisions, then the mechanism left where it was asked to be.
        let swept = match &args["sweep"] {
            Value::Null | Value::Bool(false) => Value::Null,
            steps => self.sweep(steps.as_u64().unwrap_or(72) as usize),
        };
        let moved = match args["move_to"].as_f64() {
            Some(_) if self.assembly.drive.is_none() => return Err("There is no drive yet: give `drive` (which part moves, and about or along which axis) before `move_to`.".into()),
            Some(to) => {
                let reached = self.move_to(to);
                json!({"reached": reached, "stopped_because": self.blocked.clone(), "note": "The parts' positions and the collisions below are at this point of the motion; `look` shows it. The file keeps the starting position."})
            }
            None => Value::Null,
        };
        Ok(json!({
            "drive": self.assembly.drive,
            "motion_now_at": self.driven(),
            "moved": moved,
            "sweep": swept,
            "shown_exploded": self.explode,
            "every_mate_holds": self.report.solved,
            "ways_parts_can_still_move": self.report.freedom,
            "unmet_mates": self.report.unmet,
            "collisions": collisions(&self.assembly.parts, &self.loaded),
            "collisions_note": "Pairs of parts whose material overlaps where they now sit (sampled; small overlaps under 0.15 mm are ignored). Parts not yet mated sit side by side and do not collide. A press or sliding fit of equal sizes shows no collision.",
            "invalid_mates": self.report.invalid,
            "note": "Each part's `shape` is in that part's own coordinates, which is what a mate's places use: `holes_and_shafts` are ready-made axis places and `flat_faces_largest_first` ready-made plane places. A face's normal points out of the material.",
            "parts": self.assembly.parts.iter().zip(&self.loaded).enumerate().map(|(i, (p, l))| json!({"id": p.id, "file": p.file, "fixed": p.fixed, "position": p.position, "rotation": p.rotation, "colour_in_pictures": TINTS[i % TINTS.len()].1, "shape": l.shape})).collect::<Vec<Value>>(),
            "mates": self.assembly.mates.iter().map(|m| m.id.clone()).collect::<Vec<_>>(),
        }))
    }

    /// A picture of the assembly for an agent, each part in its own colour, as a PNG. `view` is where to look from.
    pub fn picture(&mut self, view: Option<[f64; 3]>) -> Option<Vec<u8>> {
        let (mesh, owner) = self.merged();
        let mesh = mesh?;
        let (w, h) = (800usize, 600usize);
        let from = view.map(|v| Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32)).filter(|v| v.length() > 1e-6).unwrap_or(Vec3::new(1.0, 0.8, 1.0)).normalize();
        let forward = -from;
        let up = if forward.cross(Vec3::Y).length() < 1e-3 { Vec3::Z } else { Vec3::Y };
        let right = forward.cross(up).normalize();
        let up = right.cross(forward);
        let flat: Vec<(f32, f32, f32)> = mesh.positions.iter().map(|q| Vec3::from(*q)).map(|q| (q.dot(right), q.dot(up), q.dot(forward))).collect();
        let (mut low, mut high) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
        for (x, y, _) in &flat {
            low = (low.0.min(*x), low.1.min(*y));
            high = (high.0.max(*x), high.1.max(*y));
        }
        let scale = ((w as f32 - 60.0) / (high.0 - low.0).max(1e-6)).min((h as f32 - 60.0) / (high.1 - low.1).max(1e-6));
        let to_px = |x: f32, y: f32| ((x - (low.0 + high.0) / 2.0) * scale + w as f32 / 2.0, h as f32 / 2.0 - (y - (low.1 + high.1) / 2.0) * scale);
        let mut pixels = vec![[246u8, 247, 249]; w * h];
        let mut depth = vec![f32::MAX; w * h];
        let light = (from + up * 0.5 + right * 0.3).normalize();
        for (t, tri) in mesh.indices.chunks_exact(3).enumerate() {
            let v = [0, 1, 2].map(|k| flat[tri[k] as usize]);
            let s = v.map(|q| to_px(q.0, q.1));
            let area = (s[1].0 - s[0].0) * (s[2].1 - s[0].1) - (s[2].0 - s[0].0) * (s[1].1 - s[0].1);
            if area.abs() < 1e-6 {
                continue;
            }
            let normal = Vec3::from(mesh.normals[tri[0] as usize]).normalize_or_zero();
            let lit = 0.38 + 0.62 * normal.dot(light).abs();
            let tint = TINTS[owner[t] as usize % TINTS.len()].0;
            let colour = tint.map(|c| (c * lit * 255.0).clamp(0.0, 255.0) as u8);
            let (x0, x1) = (s.iter().map(|q| q.0).fold(f32::MAX, f32::min).floor().max(0.0) as usize, s.iter().map(|q| q.0).fold(f32::MIN, f32::max).ceil().min(w as f32 - 1.0) as usize);
            let (y0, y1) = (s.iter().map(|q| q.1).fold(f32::MAX, f32::min).floor().max(0.0) as usize, s.iter().map(|q| q.1).fold(f32::MIN, f32::max).ceil().min(h as f32 - 1.0) as usize);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let b0 = ((s[1].0 - px) * (s[2].1 - py) - (s[2].0 - px) * (s[1].1 - py)) / area;
                    let b1 = ((s[2].0 - px) * (s[0].1 - py) - (s[0].0 - px) * (s[2].1 - py)) / area;
                    let b2 = 1.0 - b0 - b1;
                    if b0 < -1e-4 || b1 < -1e-4 || b2 < -1e-4 {
                        continue;
                    }
                    let z = b0 * v[0].2 + b1 * v[1].2 + b2 * v[2].2;
                    if z < depth[y * w + x] {
                        depth[y * w + x] = z;
                        pixels[y * w + x] = colour;
                    }
                }
            }
        }
        let mut png = std::io::Cursor::new(Vec::new());
        let image = image::RgbImage::from_raw(w as u32, h as u32, pixels.into_iter().flatten().collect())?;
        image::DynamicImage::ImageRgb8(image).write_to(&mut png, image::ImageFormat::Png).ok()?;
        Some(png.into_inner())
    }

    /// Which colour each part has in pictures.
    pub fn colours(&self) -> String {
        self.assembly.parts.iter().enumerate().map(|(i, p)| format!("{} is {}", p.id, TINTS[i % TINTS.len()].1)).collect::<Vec<_>>().join(", ")
    }

    /// Add the first mate on offer for the two things picked.
    pub fn accept_offer(&mut self) {
        if let [a, b] = self.picks.clone().as_slice() {
            let (name, kind) = offers(a, b)[0];
            self.before_change();
            self.assembly.mates.push(Mate { id: format!("{name} 1"), kind, a: Anchor { part: a.part, place: a.place }, b: Anchor { part: b.part, place: b.place } });
            self.solve();
            self.picks.clear();
        }
    }

    /// The panel on the left. Returns whether anything moved or changed.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        let heading = |ui: &mut egui::Ui, text: &str| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new(text).size(12.0).color(theme::muted()));
            });
        };
        heading(ui, "Parts");
        let (mut remove, mut pin) = (None, None);
        for (i, part) in self.assembly.parts.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let broken = self.loaded.get(i).and_then(|l| l.error.clone());
                // The part's colour in the view.
                let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.5, Self::tint(i));
                let label = ui.label(RichText::new(format!("{}{}", if broken.is_some() { format!("{}  ", icon::WARNING) } else { String::new() }, part.id)).color(if broken.is_some() { theme::bad() } else { theme::text() }));
                if let Some(why) = broken {
                    label.on_hover_text(format!("{}: {why}", part.file));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(4.0);
                    if ui.add(egui::Button::new(RichText::new(icon::X).size(11.0).color(theme::faint())).frame(false)).on_hover_text("Take this part out of the assembly").clicked() {
                        remove = Some(i);
                    }
                    let tip = if part.fixed { "Fixed: it stays put and the others are moved to it. Click to let it move." } else { "Click to fix this part in place." };
                    if ui.add(egui::Button::new(RichText::new(icon::PUSH_PIN).size(12.0).color(if part.fixed { theme::accent() } else { theme::faint() })).frame(false)).on_hover_text(tip).clicked() {
                        pin = Some(i);
                    }
                });
            });
        }
        if let Some(i) = remove {
            self.remove_part(i);
            changed = true;
        }
        if let Some(i) = pin {
            self.before_change();
            self.assembly.parts[i].fixed = !self.assembly.parts[i].fixed;
            self.solve();
            changed = true;
        }
        if self.assembly.parts.is_empty() {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 0)).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new("Nothing here yet. Add part, in the bar above, brings part files in.").size(12.0).color(theme::faint())).wrap());
            });
        }

        heading(ui, "Mates");
        let mut drop = None;
        // A value being changed on a mate already made: which, its new kind, and whether the change is just beginning.
        let mut edit: Option<(usize, MateKind, bool)> = None;
        for (i, mate) in self.assembly.mates.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let unmet = self.report.unmet.iter().any(|u| u.0 == mate.id) || self.report.invalid.iter().any(|u| u.0 == mate.id);
                let names = |a: &Anchor| self.assembly.parts.get(a.part).map_or("?", |p| p.id.as_str()).to_string();
                let glyph = if unmet { icon::WARNING } else if mate.kind.is_coupling() { icon::GEAR } else { icon::LINK };
                ui.label(RichText::new(format!("{glyph}  {}", mate.id)).color(if unmet { theme::bad() } else { theme::text() })).on_hover_text(format!("{} and {}", names(&mate.a), names(&mate.b)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(4.0);
                    if ui.add(egui::Button::new(RichText::new(icon::X).size(11.0).color(theme::faint())).frame(false)).on_hover_text("Remove this mate").clicked() {
                        drop = Some(i);
                    }
                    let mut kind = mate.kind;
                    let field = match &mut kind {
                        MateKind::Distance { value } => Some(ui.add(egui::DragValue::new(value).speed(0.25).suffix(" mm"))),
                        MateKind::Angle { value } => Some(ui.add(egui::DragValue::new(value).speed(0.5).suffix("°").range(0.0..=180.0))),
                        MateKind::Gear { ratio } => Some(ui.add(egui::DragValue::new(ratio).speed(0.01).max_decimals(4).suffix(" : 1")).on_hover_text(format!("Turns of {} for each turn of {}. Negative: they turn opposite ways.", names(&mate.b), names(&mate.a)))),
                        MateKind::Screw { lead } => Some(ui.add(egui::DragValue::new(lead).speed(0.05).suffix(" mm/turn")).on_hover_text(format!("How far {} slides for each turn of {}.", names(&mate.b), names(&mate.a)))),
                        _ => None,
                    };
                    if let Some(field) = field {
                        if kind != mate.kind {
                            edit = Some((i, kind, !(field.dragged() && !field.drag_started())));
                        }
                    }
                });
            });
        }
        if let Some((i, kind, fresh)) = edit {
            // One step back per change, not one per pixel dragged.
            if fresh {
                self.before_change();
            } else {
                self.settle_down();
            }
            self.assembly.mates[i].kind = kind;
            self.solve();
            changed = true;
        }
        if let Some(i) = drop {
            self.before_change();
            self.assembly.mates.remove(i);
            self.solve();
            changed = true;
        }
        if self.assembly.mates.is_empty() {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 0)).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new("Click a face or edge on one part, then on another, and choose how to join them in the bar above.").size(12.0).color(theme::faint())).wrap());
            });
        }

        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(8.0);
            let movable = self.assembly.parts.iter().filter(|p| !p.fixed).count();
            let (text, color) = if !self.report.solved {
                (format!("{}  {} cannot be met. Remove one, or undo.", icon::WARNING, if self.report.unmet.len() + self.report.invalid.len() == 1 { "A mate" } else { "Some mates" }), theme::bad())
            } else if self.assembly.parts.len() < 2 {
                (String::new(), theme::muted())
            } else if self.report.freedom == 0 || movable == 0 {
                (format!("{}  Fully held", icon::CHECK_CIRCLE), theme::good())
            } else {
                (format!("Can still move in {} way{}", self.report.freedom, if self.report.freedom == 1 { "" } else { "s" }), theme::muted())
            };
            ui.label(RichText::new(text).size(12.0).color(color));
        });
        changed
    }

    /// What is picked for the mate being made, for the bar to say.
    fn picked(&self) -> String {
        self.picks.iter().map(|p| p.label.clone()).collect::<Vec<_>>().join("  +  ")
    }

    /// Join the two things picked with the first way on offer that `fits`. Returns whether a mate was made.
    fn join(&mut self, fits: &dyn Fn(&MateKind) -> bool) -> bool {
        let picks = self.picks.clone();
        let [a, b] = picks.as_slice() else { return false };
        let Some((name, kind)) = offers(a, b).into_iter().find(|o| fits(&o.1)) else { return false };
        self.before_change();
        let count = self.assembly.mates.iter().filter(|m| m.id.starts_with(name)).count();
        self.assembly.mates.push(Mate { id: format!("{name} {}", count + 1), kind, a: Anchor { part: a.part, place: a.place }, b: Anchor { part: b.part, place: b.place } });
        self.solve();
        self.picks.clear();
        true
    }

    /// One button per way of joining; each is live when it suits the two things picked.
    fn mate_buttons(&mut self, ui: &mut egui::Ui, ways: &[(&str, &str, &str, &dyn Fn(&MateKind) -> bool)]) -> bool {
        let offered: Vec<MateKind> = match self.picks.as_slice() {
            [a, b] => offers(a, b).into_iter().map(|o| o.1).collect(),
            _ => vec![],
        };
        let mut changed = false;
        for (glyph, name, tip, fits) in ways {
            let live = offered.iter().any(|k| fits(k));
            let tip = if live { tip.to_string() } else { format!("{tip}\nClick a face or edge on one part, then on another, first.") };
            if bar_button(ui, glyph, Some(name), false, live, None).on_hover_text(tip).clicked() {
                changed |= self.join(*fits);
            }
        }
        changed
    }

    /// Two short lines of text in the bar: what is going on, and what to do next.
    fn bar_note(ui: &mut egui::Ui, first: &str, second: &str, color: egui::Color32) {
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(9.0);
            ui.add(egui::Label::new(RichText::new(first).size(12.0).color(color)).truncate());
            ui.add(egui::Label::new(RichText::new(second).size(11.5).color(theme::faint())).truncate());
        });
    }

    /// The Assembly tab of the bar: bring parts in, join them, pull them apart. Returns whether the assembly changed.
    pub fn ribbon_assemble(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        if bar_button(ui, icon::PLUS, Some("Add part"), false, true, None).on_hover_text("Bring part files into the assembly").clicked() {
            for file in rfd::FileDialog::new().add_filter("SprockyCAD part", &["json"]).set_directory(&self.folder).pick_files().unwrap_or_default() {
                if !file.to_string_lossy().ends_with(".assembly.json") {
                    self.add_part(&file);
                    changed = true;
                }
            }
        }
        bar_rule(ui);
        changed |= self.mate_buttons(ui, &[
            (icon::LINK, "Mate", "Coincident: bring the two together, face against face or one on the other", &|k| matches!(k, MateKind::Coincident { flip: false })),
            (icon::ALIGN_LEFT, "Flush", "Flush: the two faces in one plane, looking the same way", &|k| matches!(k, MateKind::Coincident { flip: true })),
            (icon::TARGET, "Concentric", "Concentric: a shaft in a hole, or two edges in line", &|k| matches!(k, MateKind::Concentric)),
            (icon::EQUALS, "Parallel", "Parallel", &|k| matches!(k, MateKind::Parallel)),
            (icon::ARROW_ELBOW_UP_RIGHT, "Square", "Perpendicular: square to each other", &|k| matches!(k, MateKind::Perpendicular)),
            (icon::RULER, "Distance", "A set distance apart. Change the value in the list of mates.", &|k| matches!(k, MateKind::Distance { .. })),
            (icon::ANGLE, "Angle", "A set angle between them. Change the value in the list of mates.", &|k| matches!(k, MateKind::Angle { .. })),
        ]);
        bar_rule(ui);
        if self.assembly.parts.len() > 1 {
            let apart = self.explode > 0.0;
            if bar_button(ui, if self.explode > 0.5 { icon::ARROWS_IN } else { icon::ARROWS_OUT }, Some("Explode"), apart, true, None).on_hover_text(if self.explode > 0.5 { "Put it back together" } else { "Pull the parts apart to see how it goes together" }).clicked() && self.explode_to.is_none() {
                self.play_explode();
            }
            let mut percent = self.explode * 100.0;
            ui.spacing_mut().slider_width = 90.0;
            if ui.add(egui::Slider::new(&mut percent, 0.0..=100.0).show_value(false)).on_hover_text("How far apart the parts are shown").changed() {
                self.explode = percent / 100.0;
                self.explode_to = None;
                self.pose_changed = true;
            }
            if self.assembly.explode.iter().any(|by| by.iter().any(|v| v.abs() > 1e-9)) && bar_button(ui, icon::ARROW_COUNTER_CLOCKWISE, Some("Auto"), false, true, None).on_hover_text("Forget where parts were dragged to in the exploded view, and place them by their mates again").clicked() {
                self.before_change();
                self.assembly.explode.clear();
                changed = true;
            }
            bar_rule(ui);
        }
        match self.picks.len() {
            0 if self.assembly.parts.len() < 2 => Self::bar_note(ui, "Add the parts that go together.", "The first one is fixed; the others are moved to it.", theme::muted()),
            0 if self.explode > 0.0 => Self::bar_note(ui, "Drag a part to place it in the exploded view.", "What is mated to it goes along. Auto puts them back.", theme::muted()),
            0 => Self::bar_note(ui, "To join two parts, click a face, edge or corner on each.", "Round edges stand for the centre of a hole or shaft. Drag a part to move it.", theme::muted()),
            1 => Self::bar_note(ui, &self.picked(), "Now click a face or edge on another part.", theme::text()),
            _ => Self::bar_note(ui, &self.picked(), "Choose how to join them. Esc clears.", theme::text()),
        }
        changed
    }

    /// The Motion tab of the bar: what drives the mechanism, playing it, and the mates that carry motion across.
    pub fn ribbon_motion(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        let drive = self.assembly.drive;
        // Turn or slide: made from one edge picked on the part that drives the mechanism.
        let pick = match self.picks.as_slice() {
            [Pick { part, place: Place::Axis { .. }, .. }] => Some(self.assembly.parts[*part].fixed),
            _ => None,
        };
        let why = match (drive, pick) {
            (Some(_), _) => "Remove the drive to choose another.",
            (None, Some(true)) => "That part is fixed. Click an edge on the part that should move.",
            (None, Some(false)) => "",
            (None, None) => "Click one round edge (or a straight one) on the part that drives the mechanism first.",
        };
        for (slide, glyph, name, tip) in [(false, icon::ARROW_CLOCKWISE, "Turn", "Turn the part about the edge you picked: the centre of a round edge, or a straight edge"), (true, icon::ARROWS_HORIZONTAL, "Slide", "Slide the part along the edge you picked")] {
            let live = drive.is_none() && pick == Some(false);
            let active = drive.is_some_and(|d| d.slide == slide);
            if bar_button(ui, glyph, Some(name), active, live || active, None).on_hover_text(if why.is_empty() || active { tip.to_string() } else { format!("{tip}\n{why}") }).clicked() && live {
                self.drive_from_pick(slide);
                changed = true;
            }
        }
        bar_rule(ui);
        if let Some(mut drive) = drive {
            let name = self.assembly.parts.get(drive.part).map(|p| p.id.clone()).unwrap_or_default();
            let unit = if drive.slide { " mm" } else { "°" };
            // Its range.
            let before = drive;
            let mut starting = false;
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.add_space(5.0);
                ui.add(egui::Label::new(RichText::new(format!("{} {name}", if drive.slide { "Slide" } else { "Turn" })).size(11.5).color(theme::muted())).truncate());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let a = ui.add(egui::DragValue::new(&mut drive.from).speed(1.0).suffix(unit)).on_hover_text("Where the motion starts, from where the parts were saved");
                    ui.label(RichText::new("to").size(12.0).color(theme::muted()));
                    let b = ui.add(egui::DragValue::new(&mut drive.to).speed(1.0).suffix(unit)).on_hover_text("Where the motion ends. Whole turns go round and round; anything else runs there and back.");
                    starting = !((a.dragged() && !a.drag_started()) || (b.dragged() && !b.drag_started()));
                });
            });
            if drive != before {
                if starting {
                    self.before_change();
                } else {
                    self.settle_down();
                }
                self.assembly.drive = Some(drive);
                changed = true;
            }
            ui.add_space(4.0);
            let (low, high) = (drive.from.min(drive.to), drive.from.max(drive.to));
            if bar_button(ui, if self.playing { icon::PAUSE } else { icon::PLAY }, Some(if self.playing { "Pause" } else { "Play" }), self.playing, high > low, None).on_hover_text("Play the motion").clicked() {
                self.playing = !self.playing;
                self.blocked = None;
                if self.playing && self.driven() >= high - 1e-9 {
                    self.going = -1.0;
                }
                if self.playing && self.driven() <= low + 1e-9 {
                    self.going = 1.0;
                    // Start from the beginning of the range.
                    self.move_to(low);
                }
            }
            if bar_button(ui, icon::ARROW_COUNTER_CLOCKWISE, Some("Reset"), false, self.motion.is_some(), None).on_hover_text("Back to where it was saved").clicked() {
                self.settle_down();
                self.going = 1.0;
            }
            let mut at = self.driven();
            ui.spacing_mut().slider_width = 170.0;
            if high > low && ui.add(egui::Slider::new(&mut at, low..=high).suffix(unit).custom_formatter(move |v, _| if drive.slide { format!("{v:.1}") } else { format!("{v:.0}") })).on_hover_text("Take the mechanism through its motion by hand").changed() {
                self.playing = false;
                self.move_to(at);
            }
            ui.add_space(4.0);
            if bar_button(ui, icon::INTERSECT, Some("Collisions"), false, high > low, None).on_hover_text("Run the whole motion and list the parts that run into each other, and where").clicked() {
                self.sweep(72);
            }
            if bar_button(ui, icon::TRASH, Some("Remove"), false, true, None).on_hover_text("Remove the drive").clicked() {
                self.before_change();
                self.assembly.drive = None;
                changed = true;
            }
            bar_rule(ui);
        }
        // Parts that move each other by touching.
        changed |= self.mate_buttons(ui, &[
            (icon::GEAR, "Gear", "Gear: two parts that turn each other, as meshed gears, a belt or a chain do. Pick the axis each turns about, then set the ratio in the list of mates (negative: opposite ways).", &|k| matches!(k, MateKind::Gear { .. })),
            (icon::NUT, "Screw", "Screw: one part slides as the other turns, as a nut on a screw or a rack on a pinion. Pick the two axes, then set the travel per turn in the list of mates.", &|k| matches!(k, MateKind::Screw { .. })),
        ]);
        if drive.is_none() {
            bar_rule(ui);
            match self.picks.len() {
                0 => Self::bar_note(ui, "To see it move, click a round edge on the part that drives it.", "Then choose Turn or Slide. The other parts follow by their mates.", theme::muted()),
                1 => Self::bar_note(ui, &self.picked(), if pick == Some(true) { "That part is fixed: pick the one that should move." } else { "Turn or Slide drives it. Or click a second axis for a gear or a screw." }, theme::text()),
                _ => Self::bar_note(ui, &self.picked(), "Gear or Screw joins two axes. Esc clears.", theme::text()),
            }
        }
        changed
    }

    /// What the motion has to report: where it binds, and what the last collision check found. Each with whether it is good news.
    pub fn notices(&self) -> Vec<(String, bool)> {
        let blocked = self.blocked.iter().map(|why| (format!("{}  {why}.", icon::WARNING), false));
        blocked.chain(self.swept.iter().flatten().map(|line| (line.clone(), line.starts_with(icon::CHECK_CIRCLE)))).collect()
    }

    pub fn dismiss_notices(&mut self) {
        self.blocked = None;
        self.swept = None;
    }

    /// Forget what was picked for a mate.
    pub fn clear_picks(&mut self) -> bool {
        let had = !self.picks.is_empty();
        self.picks.clear();
        had
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part_file(dir: &Path, name: &str, commands: &[&str]) -> PathBuf {
        let mut engine = Engine::new(OcctKernel);
        for command in commands {
            assert!(engine.apply(serde_json::from_str(command).unwrap()).ok, "{command}");
        }
        let path = dir.join(name);
        assert!(engine.apply(Command::Save { path: path.to_string_lossy().into_owned() }).ok);
        path
    }

    #[test]
    fn a_mechanism_is_driven_checked_and_shown_apart() {
        use serde_json::json;
        let dir = std::env::temp_dir().join(format!("sprocky-motion-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        part_file(&dir, "plate.sprocky.json", &[
            r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[0,0],"max":[60,40]},"holes":[{"type":"circle","center":[20,15],"radius":5}]}]}}"#,
            r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":10},"op":"add"}}"#,
        ]);
        part_file(&dir, "pin.sprocky.json", &[
            r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"circle","center":[0,0],"radius":4}}]}}"#,
            r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":30},"op":"add"}}"#,
        ]);
        let mut doc = AssemblyDoc::new(dir.clone());
        let hole = json!({"type": "axis", "at": [20, 15, 0], "direction": [0, 0, 1]});
        let shaft = json!({"type": "axis", "at": [0, 0, 0], "direction": [0, 0, 1]});
        // The pin in its hole, set to slide along it; moving before there is a drive is refused.
        assert!(doc.agent(&json!({"add_parts": ["plate", "pin"], "move_to": 5})).unwrap_err().contains("no drive"));
        let made = doc
            .agent(&json!({"add_parts": ["plate", "pin"], "mates": [{"type": "concentric", "a": {"part": "plate", "place": hole}, "b": {"part": "pin", "place": shaft}}],
                "drive": {"part": "pin", "axis": shaft, "slide": true, "from": 0, "to": 40}}))
            .unwrap();
        assert_eq!(made["drive"]["part"], 1, "{made}");
        let rest = doc.assembly.parts[1].position;

        // Moved to a point of its travel: the result and the view are there; the file still holds the start.
        let moved = doc.agent(&json!({"move_to": 12})).unwrap();
        assert_eq!((moved["moved"]["reached"].as_f64(), moved["motion_now_at"].as_f64()), (Some(12.0), Some(12.0)), "{moved}");
        assert!((doc.assembly.parts[1].position[2] - rest[2] - 12.0).abs() < 1e-6);
        let file = dir.join("slide.assembly.json");
        doc.save(&file).unwrap();
        let saved = AssemblyDoc::open(&file).unwrap();
        assert!((saved.assembly.parts[1].position[2] - rest[2]).abs() < 1e-6 && saved.assembly.drive == doc.assembly.drive);
        // Reading the assembly leaves it where it was put; changing it starts from the saved position again.
        assert_eq!(doc.agent(&json!({})).unwrap()["motion_now_at"], 12.0);

        // Played by the clock it runs to the end of its range and comes back.
        doc.settle_down();
        doc.playing = true;
        let mut furthest: f64 = 0.0;
        for _ in 0..50 {
            assert!(doc.tick(0.1), "each tick shows the parts somewhere new");
            furthest = furthest.max(doc.driven());
        }
        assert!((furthest - 40.0).abs() < 1e-6 && doc.driven() < 39.0 && doc.playing && doc.blocked.is_none(), "{furthest} {}", doc.driven());

        // A 4 mm pin in a 5 mm hole touches nothing the whole way.
        let clear = doc.agent(&json!({"sweep": 20})).unwrap();
        assert_eq!((clear["sweep"]["positions_checked"].as_u64(), clear["sweep"]["collisions"].as_array().map(Vec::len)), (Some(21), Some(0)), "{clear}");
        assert_eq!(doc.driven(), 0.0, "and it is back where it started");
        // Set to slide sideways instead, it runs into the plate's wall part of the way along, and the check says where.
        let crash = doc.agent(&json!({"remove_mates": ["concentric 1"], "drive": {"part": "pin", "at": [0, 0, 0], "direction": [1, 0, 0], "slide": true, "from": 0, "to": 30}, "sweep": 30})).unwrap();
        let hit = &crash["sweep"]["collisions"][0];
        assert_eq!((hit["parts"][0].as_str(), hit["throughout"].as_bool()), (Some("plate"), Some(false)), "{crash}");
        assert!(hit["first_at"].as_f64().unwrap() > 0.5 && doc.swept.as_ref().unwrap()[0].contains("collide from"), "{crash}");

        // Shown apart, the parts are drawn further from each other; where they really are does not change.
        let together = doc.merged().0.unwrap().positions;
        let parts = doc.assembly.parts.clone();
        assert_eq!(doc.agent(&json!({"explode": 1})).unwrap()["shown_exploded"], 1.0);
        let apart = doc.merged().0.unwrap().positions;
        let widest = |p: &Vec<[f32; 3]>| p.iter().map(|q| Vec3::from(*q).length()).fold(0.0, f32::max);
        assert!(widest(&apart) > widest(&together) + 5.0 && doc.assembly.parts == parts);
        // Its animation closes it again.
        doc.play_explode();
        while doc.animating() {
            doc.tick(0.1);
        }
        assert_eq!(doc.explode, 0.0);
        // Dragged in the view, the pin goes where it is pulled (nothing holds it now), and one undo puts it back.
        doc.explode = 0.0;
        let before = doc.assembly.parts[1].position;
        assert!(doc.can_drag(1) && !doc.can_drag(0), "the plate is fixed");
        let grab = doc.drag_start(1, Vec3::new(before[0] as f32, before[1] as f32, before[2] as f32)).unwrap();
        doc.drag_to(1, grab, Vec3::new(before[0] as f32 + 7.0, before[1] as f32, before[2] as f32 + 3.0));
        let after = doc.assembly.parts[1].position;
        assert!((after[0] - before[0] - 7.0).abs() < 1e-4 && (after[2] - before[2] - 3.0).abs() < 1e-4, "{after:?}");
        doc.undo();
        assert_eq!(doc.assembly.parts[1].position, before);
        // Shown apart, dragging changes only where it is shown apart: any part, the fixed one included.
        doc.explode = 0.5;
        assert!(doc.can_drag(0));
        let shown = doc.shown()[1].position;
        let grab = doc.drag_start(1, Vec3::new(shown[0] as f32, shown[1] as f32, shown[2] as f32)).unwrap();
        doc.drag_to(1, grab, Vec3::new(shown[0] as f32, shown[1] as f32 + 10.0, shown[2] as f32));
        assert_eq!(doc.assembly.parts[1].position, before, "the part itself has not moved");
        assert!((doc.shown()[1].position[1] - shown[1] - 10.0).abs() < 1e-4);
        assert!((doc.assembly.explode[1][1] - 20.0).abs() < 1e-4, "kept as how far it goes when fully apart");
        doc.explode = 0.0;

        // A corner of the plate and the rim of the pin: the corner can sit on the pin's axis.
        let (mesh, owner) = doc.merged();
        let (faces, edges) = (crate::faces::FaceMap::build_with(mesh.as_ref().unwrap(), &owner), crate::faces::EdgeMap::build(mesh.as_ref().unwrap()));
        let corners = edges.corners();
        assert_eq!(corners.iter().filter(|c| doc.part_of_edge(c.1) == Some(0)).count(), 8, "a plate has eight corners; holes and the pin have none");
        let (at, edge) = *corners.iter().find(|c| c.0.distance(Vec3::new(60.0, 40.0, 10.0)) < 1e-3).expect("the far top corner");
        doc.follow_selection(&faces, &edges, None, &[]);
        doc.pick_corner(edge, at);
        assert!(matches!(doc.picks[0].place, Place::Point { at } if (at[0] - 60.0).abs() < 1e-4 && (at[2] - 10.0).abs() < 1e-4));
        assert_eq!(doc.picked_corners().len(), 1);
        let rim = edges.find([before[0] + 4.0, before[1], before[2]]).expect("the foot of the pin");
        doc.follow_selection(&faces, &edges, None, &[rim]);
        assert_eq!(offers(&doc.picks[0], &doc.picks[1])[0].0, "Corner on the edge");
        assert!(doc.join(&|k| matches!(k, MateKind::Coincident { flip: false })));
        let pin = &doc.assembly.parts[1];
        let foot = pin.point([0.0, 0.0, 0.0]);
        assert!(doc.report.solved && (foot[0] - 60.0).abs() < 1e-4 && (foot[1] - 40.0).abs() < 1e-4, "the pin's axis now passes through that corner: {foot:?}");
        doc.undo();

        // A gear mate is made the same way as any other, and removing the driven part removes the drive.
        doc.agent(&json!({"mates": [{"id": "mesh", "type": "gear", "ratio": -0.5, "a": {"part": "plate", "place": hole}, "b": {"part": "pin", "place": shaft}}]})).unwrap();
        assert!(matches!(doc.assembly.mates.last().unwrap().kind, MateKind::Gear { ratio } if ratio == -0.5));
        doc.remove_part(1);
        assert!(doc.assembly.drive.is_none() && doc.assembly.mates.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parts_are_loaded_placed_and_mated_from_what_is_clicked() {
        let dir = std::env::temp_dir().join(format!("sprocky-assembly-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A 60 x 40 x 10 plate with a 10 mm hole at (20, 15), and a 10 mm pin 30 long.
        let plate = part_file(&dir, "plate.sprocky.json", &[
            r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[0,0],"max":[60,40]},"holes":[{"type":"circle","center":[20,15],"radius":5}]}]}}"#,
            r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":10},"op":"add"}}"#,
        ]);
        let pin = part_file(&dir, "pin.sprocky.json", &[
            r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"circle","center":[0,0],"radius":5}}]}}"#,
            r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":30},"op":"add"}}"#,
        ]);
        let mut doc = AssemblyDoc::new(dir.clone());
        doc.add_part(&plate);
        doc.add_part(&pin);
        assert_eq!(doc.assembly.parts.iter().map(|p| (p.id.as_str(), p.file.as_str(), p.fixed)).collect::<Vec<_>>(), [("plate", "plate.sprocky.json", true), ("pin", "pin.sprocky.json", false)]);
        assert!(doc.assembly.parts[1].position[0] > 60.0, "the pin is set down clear of the plate");

        // What the view shows: both parts, the pin moved over, each triangle knowing its part.
        let (mesh, owner) = doc.merged();
        let mesh = mesh.unwrap();
        assert_eq!(owner.len(), mesh.indices.len() / 3);
        assert!(owner.contains(&0) && owner.contains(&1));
        let faces = crate::faces::FaceMap::build_with(&mesh, &owner);
        let edges = crate::faces::EdgeMap::build(&mesh);

        // Click the rim of the hole on top of the plate, then the rim at the foot of the pin: concentric is offered first.
        let rim = |at: [f64; 3]| edges.find(at).expect("an edge there");
        let pin_at = doc.assembly.parts[1].position;
        let hole_rim = rim([20.0, 20.0, 10.0]);
        doc.follow_selection(&faces, &edges, None, &[hole_rim]);
        doc.follow_selection(&faces, &edges, None, &[hole_rim, rim([pin_at[0], 5.0, 0.0])]);
        assert_eq!(doc.picks.iter().map(|p| (p.part, p.round)).collect::<Vec<_>>(), [(0, true), (1, true)]);
        let (a, b) = (doc.picks[0].clone(), doc.picks[1].clone());
        assert_eq!(offers(&a, &b)[0].0, "Concentric");
        // The bar's buttons join them: a way that does not suit two round edges does nothing, one that does makes the mate.
        assert!(!doc.join(&|k| matches!(k, MateKind::Coincident { flip: true })) && doc.assembly.mates.is_empty() && doc.picks.len() == 2);
        assert!(doc.join(&|k| matches!(k, MateKind::Concentric)));
        assert_eq!((doc.assembly.mates[0].id.as_str(), doc.picks.len()), ("Concentric 1", 0));
        assert!(doc.report.solved, "{:?}", doc.report);
        // One round edge picked on a part that can move is enough to drive it.
        let (mesh, owner) = doc.merged();
        let (faces, edges) = (crate::faces::FaceMap::build_with(mesh.as_ref().unwrap(), &owner), crate::faces::EdgeMap::build(mesh.as_ref().unwrap()));
        doc.follow_selection(&faces, &edges, None, &[]);
        doc.follow_selection(&faces, &edges, None, &[edges.find([25.0, 15.0, doc.assembly.parts[1].position[2]]).expect("the pin's rim, now in the hole")]);
        doc.drive_from_pick(false);
        assert!(doc.assembly.drive.is_some_and(|d| d.part == 1 && !d.slide) && doc.picks.is_empty());
        assert_eq!(doc.move_to(90.0), 90.0);
        doc.undo();
        assert!(doc.assembly.drive.is_none() && doc.assembly.mates.len() == 1 && doc.driven() == 0.0);
        // The pin's axis now runs through the hole.
        let pin_now = &doc.assembly.parts[1];
        let foot = pin_now.point([0.0, 0.0, 0.0]);
        assert!((foot[0] - 20.0).abs() < 1e-4 && (foot[1] - 15.0).abs() < 1e-4, "{foot:?}");

        // Saved and opened again, it is the same assembly, solved, with its parts found beside it.
        let file = dir.join("fit.assembly.json");
        doc.save(&file).unwrap();
        let again = AssemblyDoc::open(&file).unwrap();
        assert!(again.report.solved && again.assembly.mates.len() == 1 && again.loaded.iter().all(|l| l.mesh.is_some()));

        // An agent does the same by name, and a mistake changes nothing.
        let mut built = AssemblyDoc::new(dir.clone());
        let missing = built.agent(&serde_json::json!({"add_parts": ["plate", "bolt"]})).unwrap_err();
        assert!(missing.contains("bolt") && built.assembly.parts.is_empty() && built.loaded.is_empty(), "{missing}");
        let result = built
            .agent(&serde_json::json!({"add_parts": ["plate", "pin"], "mates": [
                {"type": "concentric", "a": {"part": "plate", "place": {"type": "axis", "at": [20, 15, 0], "direction": [0, 0, 1]}}, "b": {"part": "Pin", "place": {"type": "axis", "at": [0, 0, 0], "direction": [0, 0, 1]}}},
                {"type": "coincident", "flip": true, "a": {"part": 0, "place": {"type": "plane", "at": [0, 0, 10], "normal": [0, 0, 1]}}, "b": {"part": 1, "place": {"type": "plane", "at": [0, 0, 30], "normal": [0, 0, 1]}}}]}))
            .unwrap();
        assert_eq!((result["every_mate_holds"].as_bool(), result["ways_parts_can_still_move"].as_u64()), (Some(true), Some(1)), "{result}");
        let top = built.assembly.parts[1].point([0.0, 0.0, 30.0]);
        assert!((top[0] - 20.0).abs() < 1e-4 && (top[1] - 15.0).abs() < 1e-4 && (top[2] - 10.0).abs() < 1e-4, "the pin's top is flush with the plate's: {top:?}");
        assert!(built.agent(&serde_json::json!({"mates": [{"type": "parallel", "a": {"part": "lid", "place": {}}, "b": {"part": 0, "place": {}}}]})).unwrap_err().contains("lid"));
        assert_eq!(built.assembly.mates.len(), 2);
        // The agent is told each part's shape in the terms mates use: the plate's hole is listed as an axis, its big faces as planes.
        let plate_shape = &result["parts"][0]["shape"];
        let hole = &plate_shape["holes_and_shafts"][0];
        assert_eq!((hole["diameter"].as_f64(), hole["length"].as_f64(), &hole["place"]["direction"]), (Some(10.0), Some(10.0), &serde_json::json!([0.0, 0.0, 1.0])), "{hole}");
        assert_eq!((hole["place"]["at"][0].as_f64(), hole["place"]["at"][1].as_f64()), (Some(20.0), Some(15.0)));
        assert!((plate_shape["flat_faces_largest_first"][0]["area_mm2"].as_f64().unwrap() - (2400.0 - std::f64::consts::PI * 25.0)).abs() < 3.0);
        assert_eq!(plate_shape["extent"]["max"], serde_json::json!([60.0, 40.0, 10.0]));
        assert_eq!(result["parts"][1]["colour_in_pictures"], "orange");
        // Nothing collides with the pin in its hole (same size) ... until the pin is pushed sideways into the plate.
        assert_eq!(result["collisions"], serde_json::json!([]), "{}", result["collisions"]);
        let mut clash = AssemblyDoc::new(dir.clone());
        clash.agent(&serde_json::json!({"add_parts": ["plate", "pin"]})).unwrap();
        clash.assembly.parts[1].position = [45.0, 30.0, 0.0];
        let hit = collisions(&clash.assembly.parts, &clash.loaded);
        assert!(hit.len() == 1 && hit[0]["parts"] == serde_json::json!(["plate", "pin"]) || hit[0]["parts"] == serde_json::json!(["pin", "plate"]), "{hit:?}");
        // A part is described in full: how it was built, its one hole, and an outline with four corners.
        let known = inspect(&plate).unwrap();
        assert_eq!(known["features_in_full"].as_array().unwrap().len(), 2);
        assert_eq!((known["shape"]["outline"]["peaks"].as_u64(), known["shape"]["hole_patterns"].as_array().map(Vec::len)), (Some(4), Some(0)), "{}", known["shape"]["outline"]);
        assert_eq!(inspect(&pin).unwrap()["shape"]["outline"]["peaks"], 0, "a round pin has no peaks");
        // A lobed disc with a ring of holes, as in a cycloidal drive: its lobes and its hole pattern are counted.
        let disc = part_file(&dir, "disc.sprocky.json", &[
            r##"{"cmd": "add", "feature": {"id": "s", "type": "sketch", "plane": "xy", "profiles": [{"outer": {"type": "spline", "points": [[32.0, 0.0], [31.6961, 1.5099], [30.8596, 2.9467], [29.6946, 4.2694], [28.4759, 5.4883], [27.4711, 6.6644], [26.8658, 7.8885], [26.7132, 9.2455], [26.9227, 10.7782], [27.289, 12.4625], [27.5539, 14.205], [27.4808, 15.866], [26.9201, 17.3005], [25.8482, 18.4064], [24.3676, 19.1629], [22.6725, 19.6458], [20.9883, 20.0123], [19.5071, 20.4585], [18.3361, 21.161], [17.4741, 22.2201], [16.8217, 23.6227], [16.2192, 25.2376], [15.5, 26.8468], [14.5405, 28.2046], [13.2933, 29.1082], [11.7936, 29.459], [10.1391, 29.295], [8.452, 28.7848], [6.837, 28.1825], [5.3497, 27.7571], [3.9848, 27.715], [2.687, 28.1399], [1.3799, 28.9672], [0.0, 30.0], [-1.475, 30.9649], [-3.0163, 31.5884], [-4.5541, 31.6743], [-6.0053, 31.1586], [-7.3085, 30.1262], [-8.452, 28.7848], [-9.485, 27.405], [-10.5061, 26.2431], [-11.6316, 25.4697], [-12.9531, 25.1256], [-14.5, 25.1147], [-16.2192, 25.2376], [-17.9818, 25.2519], [-19.6155, 24.9431], [-20.9555, 24.184], [-21.8976, 22.9656], [-22.4358, 21.3924], [-22.6725, 19.6458], [-22.7955, 17.9266], [-23.0264, 16.397], [-23.5551, 15.1379], [-24.4808, 14.134], [-25.7762, 13.2886], [-27.289, 12.4625], [-28.7794, 11.5215], [-29.9868, 10.3785], [-30.7038, 9.0154], [-30.8376, 7.4811], [-30.4398, 5.8668], [-29.6946, 4.2694], [-28.8687, 2.7566], [-28.2359, 1.345], [-28.0, 0.0], [-28.2359, -1.345], [-28.8687, -2.7566], [-29.6946, -4.2694], [-30.4398, -5.8668], [-30.8376, -7.4811], [-30.7038, -9.0154], [-29.9868, -10.3785], [-28.7794, -11.5215], [-27.289, -12.4625], [-25.7762, -13.2886], [-24.4808, -14.134], [-23.5551, -15.1379], [-23.0264, -16.397], [-22.7955, -17.9266], [-22.6725, -19.6458], [-22.4358, -21.3924], [-21.8976, -22.9656], [-20.9555, -24.184], [-19.6155, -24.9431], [-17.9818, -25.2519], [-16.2192, -25.2376], [-14.5, -25.1147], [-12.9531, -25.1256], [-11.6316, -25.4697], [-10.5061, -26.2431], [-9.485, -27.405], [-8.452, -28.7848], [-7.3085, -30.1262], [-6.0053, -31.1586], [-4.5541, -31.6743], [-3.0163, -31.5884], [-1.475, -30.9649], [-0.0, -30.0], [1.3799, -28.9672], [2.687, -28.1399], [3.9848, -27.715], [5.3497, -27.7571], [6.837, -28.1825], [8.452, -28.7848], [10.1391, -29.295], [11.7936, -29.459], [13.2933, -29.1082], [14.5405, -28.2046], [15.5, -26.8468], [16.2192, -25.2376], [16.8217, -23.6227], [17.4741, -22.2201], [18.3361, -21.161], [19.5071, -20.4585], [20.9883, -20.0123], [22.6725, -19.6458], [24.3676, -19.1629], [25.8482, -18.4064], [26.9201, -17.3005], [27.4808, -15.866], [27.5539, -14.205], [27.289, -12.4625], [26.9227, -10.7782], [26.7132, -9.2455], [26.8658, -7.8885], [27.4711, -6.6644], [28.4759, -5.4883], [29.6946, -4.2694], [30.8596, -2.9467], [31.6961, -1.5099]]}, "holes": [{"type": "circle", "center": [20.0, 0.0], "radius": 3}, {"type": "circle", "center": [10.0, 17.3205], "radius": 3}, {"type": "circle", "center": [-10.0, 17.3205], "radius": 3}, {"type": "circle", "center": [-20.0, 0.0], "radius": 3}, {"type": "circle", "center": [-10.0, -17.3205], "radius": 3}, {"type": "circle", "center": [10.0, -17.3205], "radius": 3}]}]}}"##,
            r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":8},"op":"add"}}"#,
        ]);
        let disc = inspect(&disc).unwrap();
        assert_eq!(disc["shape"]["outline"]["peaks"], 11, "{}", disc["shape"]["outline"]);
        assert!((disc["shape"]["outline"]["largest_diameter"].as_f64().unwrap() - 64.0).abs() < 0.2 && (disc["shape"]["outline"]["smallest_diameter"].as_f64().unwrap() - 56.0).abs() < 0.2);
        let ring = &disc["shape"]["hole_patterns"][0];
        assert_eq!((ring["count"].as_u64(), ring["hole_diameter"].as_f64(), ring["on_circle_of_diameter"].as_f64().map(|d| (d * 10.0).round() / 10.0)), (Some(6), Some(6.0), Some(40.0)), "{ring}");
        // And it can look: a picture with both parts' colours in it.
        let png = built.picture(None).unwrap();
        let seen = image::load_from_memory(&png).unwrap().to_rgb8();
        let has = |near: [f32; 3]| seen.pixels().any(|p| (0..3).all(|k| (p.0[k] as f32 / 255.0 - near[k] * 0.9).abs() < 0.2));
        assert!(png.starts_with(b"\x89PNG") && has(TINTS[0].0) && has(TINTS[1].0));

        // Taking the plate out takes its mate with it; undo brings both back.
        doc.remove_part(0);
        assert!(doc.assembly.mates.is_empty() && doc.assembly.parts.len() == 1);
        doc.undo();
        assert!(doc.assembly.mates.len() == 1 && doc.assembly.parts.len() == 2 && doc.loaded.len() == 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
