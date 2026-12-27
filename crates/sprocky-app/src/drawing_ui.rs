//! A drawing in the window: the sheet with its views, dimensions and notes,
//! the tools that put them there, and the tools for drawing on it by hand.
//!
//! The sheet is laid out by `sprocky_core::drawing`; this file loads the parts
//! and assemblies the views show, draws the page, and turns clicks into
//! changes to the drawing.

use crate::app::{bar_button, bar_rule};
use crate::theme;
use eframe::egui::{self, Align, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use egui_phosphor::regular as icon;
use sprocky_core::drawing::{self, Anchor, Balloon, Break, Detail, DimKind, Dimension, Drawing, Entity, Look, Mark, Note, Page, Pen, Shown, View, P2, V3};
use sprocky_core::{Command, Engine, RenderMesh};
use sprocky_occt::OcctKernel;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What a view is made from: a part's shape, or an assembly's with each part known.
struct Source {
    mesh: RenderMesh,
    /// For an assembly: which part each triangle belongs to, and the parts' names.
    owner: Vec<u32>,
    parts: Vec<String>,
}

/// What the pointer does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Select,
    Dimension,
    Note,
    Balloon,
    Detail,
    /// Putting a view on the sheet: the first of a part, or one projected from a view already there.
    Place,
    Angle,
    Break,
    Auxiliary,
    Trim,
    Offset,
    Mirror,
    Line,
    Rectangle,
    Circle,
    Arc,
    Text,
}

/// Something on the sheet that can be selected, moved and deleted.
#[derive(Clone, PartialEq, Debug)]
enum Pick {
    View(String),
    Dimension(usize),
    Note(usize),
    Balloon(usize),
    Entity(usize),
    PartsList,
}

/// A place the pointer snapped to: on the sheet, and in a view's model if it is on one.
#[derive(Clone, Debug)]
struct Snap {
    at: P2,
    view: Option<String>,
    model: V3,
    /// A circle's centre and a point on it, when the snap is to a circle.
    circle: Option<(V3, V3)>,
}

/// A view being put on the sheet with the pointer: of which file, and from which view it is projected, if any.
#[derive(Clone, Debug)]
struct Placing {
    source: String,
    parent: Option<String>,
}

pub struct DrawingDoc {
    pub drawing: Drawing,
    /// Where the files the views name are looked for.
    pub folder: PathBuf,
    sources: HashMap<String, Result<Source, String>>,
    /// What each view shows, and what it was made from, to know when to make it again.
    shown: HashMap<String, (String, Shown)>,
    page: Page,
    stale: bool,
    undo: Vec<Drawing>,
    /// Sheet millimetres to screen points, and where the sheet's middle is from the middle of the view.
    zoom: f32,
    pan: Vec2,
    fitted: bool,
    pub tool: Tool,
    pen: Pen,
    selected: Option<Pick>,
    /// The points clicked so far with the tool in hand.
    clicks: Vec<Snap>,
    /// Being moved with the pointer: what, and whether the change has been noted for undo.
    dragging: Option<Pick>,
    /// Text being typed: for which note or drawn text, and the words so far.
    typing: Option<(Pick, String)>,
    /// The view following the pointer until it is put down.
    placing: Option<Placing>,
    /// While a view is dragged: from the pointer to its middle, and the lines it has fallen into step with.
    grab: P2,
    guides: Vec<[P2; 2]>,
    /// A file was just let go over the sheet: put its view down where the pointer is.
    dropped: bool,
    /// How far the Offset tool sets its copy off, in mm.
    pub offset_by: f64,
    /// A size typed while drawing, to make the thing exactly that big.
    typed: String,
    /// Dimensions whose points should be looked up in the model again.
    rehold: bool,
    /// How many dimension points have lost the edge they measured from.
    lost: usize,
    /// Which file new views show.
    pub of: String,
    /// First-angle projection (the top view goes below the front), as ISO and ABNT have it; otherwise third-angle.
    pub first_angle: bool,
}

/// A part's shape, as a drawing shows it.
fn part_mesh(path: &Path) -> Result<RenderMesh, String> {
    let mut engine = Engine::new(OcctKernel);
    let opened = engine.apply(Command::Open { path: path.to_string_lossy().into_owned() });
    if let Some(e) = opened.error {
        return Err(e.message);
    }
    let mut mesh = engine.render_mesh(0.02).ok_or("this part has no solid body")??;
    crate::outline::without_seams(&mut mesh);
    Ok(mesh)
}

fn load(folder: &Path, source: &str, exploded: f64) -> Result<Source, String> {
    let path = folder.join(source);
    if !path.exists() {
        return Err(format!("{source} is not in the project"));
    }
    if source.ends_with(".assembly.json") {
        let mut doc = crate::assembly_ui::AssemblyDoc::open(&path)?;
        doc.explode = exploded as f32;
        let (mesh, owner) = doc.merged();
        let parts = doc.assembly.parts.iter().map(|p| p.id.clone()).collect();
        Ok(Source { mesh: mesh.ok_or("the assembly has no parts with a shape")?, owner, parts })
    } else {
        Ok(Source { mesh: part_mesh(&path)?, owner: vec![], parts: vec![] })
    }
}

impl DrawingDoc {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            drawing: Drawing::default(),
            folder,
            sources: HashMap::new(),
            shown: HashMap::new(),
            page: Page::default(),
            stale: true,
            undo: vec![],
            zoom: 2.0,
            pan: Vec2::ZERO,
            fitted: false,
            tool: Tool::Select,
            pen: Pen::Thick,
            selected: None,
            clicks: vec![],
            dragging: None,
            typing: None,
            of: String::new(),
            first_angle: true,
            placing: None,
            grab: [0.0; 2],
            guides: vec![],
            dropped: false,
            offset_by: 5.0,
            typed: String::new(),
            rehold: true,
            lost: 0,
        }
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let drawing: Drawing = serde_json::from_str(&text).map_err(|e| format!("this is not a drawing file ({e})"))?;
        let mut doc = Self::new(path.parent().map(Path::to_path_buf).unwrap_or_default());
        doc.of = drawing.views.first().map(|v| v.source.clone()).unwrap_or_default();
        doc.drawing = drawing;
        Ok(doc)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        std::fs::write(path, serde_json::to_string_pretty(&self.drawing).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    }

    /// A drawing of one part or assembly, with the usual views laid out to fit the sheet.
    pub fn of_file(folder: PathBuf, source: &str, title: &str) -> Self {
        let mut doc = Self::new(folder);
        doc.of = source.to_string();
        doc.drawing.title.title = title.to_string();
        doc.standard_views();
        doc.undo.clear();
        doc
    }

    fn changed(&mut self) {
        self.rehold = true;
        self.undo.push(self.drawing.clone());
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.stale = true;
    }

    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some(before) => {
                self.drawing = before;
                self.stale = true;
                self.selected = None;
                self.clicks.clear();
                true
            }
            None => false,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// A file of the project changed on disk: views of it are made again.
    pub fn file_changed(&mut self, file: &Path) {
        self.rehold = true;
        let folder = self.folder.clone();
        self.sources.retain(|source, _| crate::project::tidy(&folder.join(source.split('#').next().unwrap_or(source))) != crate::project::tidy(file));
        self.shown.clear();
        self.stale = true;
    }

    /// A file was renamed or moved: views that show it follow.
    pub fn file_renamed(&mut self, own: Option<&Path>, from: &Path, to: &Path) -> bool {
        let tidy = crate::project::tidy;
        let folder = if own.is_some_and(|own| tidy(own) == tidy(to)) { to.parent().map(Path::to_path_buf).unwrap_or_default() } else { self.folder.clone() };
        let mut changed = folder != self.folder;
        for view in &mut self.drawing.views {
            let target = tidy(&self.folder.join(&view.source));
            let target = if target == tidy(from) { to.to_path_buf() } else { target };
            let now = crate::project::relative(&folder, &target);
            if now != view.source {
                view.source = now;
                changed = true;
            }
        }
        self.folder = folder;
        if changed {
            self.sources.clear();
            self.shown.clear();
            self.stale = true;
        }
        changed
    }

    /// Work out what every view shows, and lay the sheet out again, if anything changed.
    fn refresh(&mut self) {
        if !self.stale {
            return;
        }
        self.stale = false;
        // The files first, so that dimensions can be brought up to date before anything is laid out.
        for view in &self.drawing.views {
            let key = format!("{}#{}", view.source, view.exploded);
            if !self.sources.contains_key(&key) {
                let loaded = load(&self.folder, &view.source, view.exploded);
                self.sources.insert(key, loaded);
                self.rehold = true;
            }
        }
        if std::mem::take(&mut self.rehold) {
            // Each dimension point holds on to an end or a round edge of the part. Points not holding on to anything
            // yet take hold of what is under them; the others move to where their edge is now.
            self.lost = 0;
            for dimension in &mut self.drawing.dimensions {
                let Some(view) = dimension.view.as_ref().and_then(|id| self.drawing.views.iter().find(|v| &v.id == id)) else { continue };
                if view.exploded != 0.0 {
                    continue;
                }
                let Some(Ok(source)) = self.sources.get(&format!("{}#{}", view.source, view.exploded)) else { continue };
                if matches!(dimension.kind, DimKind::Diameter | DimKind::Radius) {
                    // A circle's size is held by its middle alone: the point on it keeps its direction and goes
                    // out to wherever the circle now is.
                    if dimension.hold[0].is_none() {
                        dimension.hold[0] = drawing::hold_at(&source.mesh, dimension.a);
                    }
                    if let Some(drawing::Hold::Centre { edge }) = dimension.hold[0] {
                        match drawing::round(&source.mesh, edge) {
                            Some((centre, radius)) => {
                                let out = [0, 1, 2].map(|k| dimension.b[k] - dimension.a[k]);
                                let far = (out[0] * out[0] + out[1] * out[1] + out[2] * out[2]).sqrt();
                                if far > 1e-9 {
                                    dimension.a = centre;
                                    dimension.b = [0, 1, 2].map(|k| centre[k] + out[k] / far * radius);
                                }
                            }
                            None => self.lost += 1,
                        }
                    }
                    continue;
                }
                let mut c = dimension.c.unwrap_or_default();
                let count = if dimension.c.is_some() { 3 } else { 2 };
                for (k, point) in [&mut dimension.a, &mut dimension.b, &mut c].into_iter().enumerate().take(count) {
                    match dimension.hold[k] {
                        None => dimension.hold[k] = drawing::hold_at(&source.mesh, *point),
                        Some(hold) => match drawing::held(&source.mesh, hold) {
                            Some(now) => *point = now,
                            None => self.lost += 1,
                        },
                    }
                }
                if dimension.c.is_some() {
                    dimension.c = Some(c);
                }
            }
        }
        let mut shown = HashMap::new();
        for view in &self.drawing.views {
            // An assembly is loaded once for each amount it is shown apart.
            let key = format!("{}#{}", view.source, view.exploded);
            if !self.sources.contains_key(&key) {
                let loaded = load(&self.folder, &view.source, view.exploded);
                self.sources.insert(key.clone(), loaded);
            }
            let Some(Ok(source)) = self.sources.get(&key) else { continue };
            let made_from = format!("{key}|{:?}|{}|{:?}", view.look, view.hidden, view.cut);
            let ready = match self.shown.remove(&view.id) {
                Some((from, ready)) if from == made_from => ready,
                _ => {
                    let projection = drawing::project(&source.mesh, view.look, view.hidden, view.cut);
                    // Where the middle of each part of an assembly falls, for its balloon to point at.
                    let mut sums: Vec<(P2, f64)> = vec![([0.0; 2], 0.0); source.parts.len()];
                    for (t, owner) in source.mesh.indices.chunks_exact(3).zip(&source.owner) {
                        for i in t {
                            let p = source.mesh.positions[*i as usize];
                            let flat = view.look.flat([p[0] as f64, p[1] as f64, p[2] as f64]).0;
                            if let Some(sum) = sums.get_mut(*owner as usize) {
                                sum.0 = [sum.0[0] + flat[0], sum.0[1] + flat[1]];
                                sum.1 += 1.0;
                            }
                        }
                    }
                    let parts = source.parts.iter().zip(&sums).map(|(name, (sum, n))| (name.clone(), [sum[0] / n.max(1.0), sum[1] / n.max(1.0)])).collect();
                    Shown { projection, parts }
                }
            };
            shown.insert(view.id.clone(), (made_from, ready));
        }
        self.shown = shown;
        let plain: HashMap<String, Shown> = self.shown.iter().map(|(id, (_, s))| (id.clone(), s.clone())).collect();
        self.page = drawing::layout(&self.drawing, &plain);
        // Say why a file could not be shown, not only that it could not.
        for view in &self.drawing.views {
            if let Some(Err(why)) = self.sources.get(&format!("{}#{}", view.source, view.exploded)) {
                self.page.problems.push(format!("{}: {why}", view.source));
            }
        }
        if self.lost > 0 {
            self.page.problems.push(format!("{} of the dimensions' points no longer {} the edge {} measured from; {} shown where {} last.", self.lost, if self.lost == 1 { "has" } else { "have" }, if self.lost == 1 { "it" } else { "they" }, if self.lost == 1 { "it is" } else { "they are" }, if self.lost == 1 { "it was" } else { "they were" }));
        }
        self.page.problems.dedup();
    }

    /// The sheet as it stands, laid out.
    pub fn page(&mut self) -> &Page {
        self.refresh();
        &self.page
    }

    fn view(&self, id: &str) -> Option<&View> {
        self.drawing.views.iter().find(|v| v.id == id)
    }

    fn fresh_id(&self, look: Look, cut: bool) -> String {
        let base = if cut { "section".to_string() } else { look.name().to_lowercase() };
        (1..).map(|n| if n == 1 { base.clone() } else { format!("{base} {n}") }).find(|id| self.view(id).is_none()).unwrap_or(base)
    }

    /// How big a view of `source` is on paper at scale 1, looking a given way.
    fn extent(&mut self, source: &str, look: Look) -> Option<P2> {
        let key = format!("{source}#0");
        if !self.sources.contains_key(&key) {
            let loaded = load(&self.folder, source, 0.0);
            self.sources.insert(key.clone(), loaded);
        }
        let mesh = &self.sources.get(&key)?.as_ref().ok()?.mesh;
        let (mut low, mut high) = ([f64::MAX; 2], [f64::MIN; 2]);
        for p in &mesh.positions {
            let flat = look.flat([p[0] as f64, p[1] as f64, p[2] as f64]).0;
            for k in 0..2 {
                low[k] = low[k].min(flat[k]);
                high[k] = high[k].max(flat[k]);
            }
        }
        (low[0] <= high[0]).then_some([high[0] - low[0], high[1] - low[1]])
    }

    /// Add a view of the file in hand, placed where there is room.
    pub fn add_view(&mut self, look: Look, cut: bool) -> Option<String> {
        if self.of.is_empty() {
            return None;
        }
        self.changed();
        let [width, height] = self.drawing.sheet.size_mm();
        let scale = self.drawing.views.first().map_or(1.0, |v| v.scale);
        // To the right of what is there, or in the middle of an empty sheet.
        let right = self.page().views.iter().map(|v| v.2[0]).fold(f64::MIN, f64::max);
        let size = self.extent(&self.of.clone(), look).unwrap_or([40.0, 40.0]);
        let at = if right == f64::MIN { [width / 2.0, height / 2.0 + 15.0] } else { [(right + 20.0 + size[0] * scale / 2.0).min(width - 20.0 - size[0] * scale / 2.0), height / 2.0 + 15.0] };
        let id = self.fresh_id(look, cut);
        // A section starts through the middle of the part.
        let depth = cut.then(|| {
            let key = format!("{}#0", self.of);
            match self.sources.get(&key) {
                Some(Ok(source)) => {
                    let depths = source.mesh.positions.iter().map(|p| look.flat([p[0] as f64, p[1] as f64, p[2] as f64]).1);
                    let (low, high) = depths.fold((f64::MAX, f64::MIN), |(lo, hi), d| (lo.min(d), hi.max(d)));
                    ((low + high) / 2.0 * 100.0).round() / 100.0
                }
                _ => 0.0,
            }
        });
        self.drawing.views.push(View { id: id.clone(), source: self.of.clone(), look, at, scale, hidden: !cut && look != Look::Iso, cut: depth, exploded: 0.0, detail: None, broken: None });
        self.selected = Some(Pick::View(id.clone()));
        self.stale = true;
        Some(id)
    }

    /// Start putting a file's first view on the sheet: it follows the pointer until a click.
    pub fn begin_placing(&mut self, source: &str) {
        self.of = source.to_string();
        self.placing = Some(Placing { source: source.to_string(), parent: None });
        self.tool = Tool::Place;
        self.clicks.clear();
        self.selected = None;
    }

    /// A file let go over the sheet: its front view goes where the pointer is.
    pub fn drop_file(&mut self, source: &str) {
        self.begin_placing(source);
        self.dropped = true;
    }

    /// Start projecting views from the selected view, or the first one.
    pub fn begin_projecting(&mut self) -> bool {
        let parent = match &self.selected {
            Some(Pick::View(id)) => self.view(id).cloned(),
            _ => self.drawing.views.iter().find(|v| v.detail.is_none()).cloned(),
        };
        let Some(view) = parent.filter(|v| v.detail.is_none()) else { return false };
        self.of = view.source.clone();
        self.placing = Some(Placing { source: view.source.clone(), parent: Some(view.id) });
        self.tool = Tool::Place;
        self.clicks.clear();
        true
    }

    /// Put a point in line with the middles of the other views when it is nearly so. Returns the lines it fell on.
    fn aligned(&self, skip: Option<&str>, at: P2) -> (P2, Vec<[P2; 2]>) {
        let near = 7.0 / self.zoom.max(1e-3) as f64;
        let (mut at, mut guides) = (at, vec![]);
        for k in 0..2 {
            let best = self.drawing.views.iter().filter(|v| Some(v.id.as_str()) != skip).map(|v| v.at).filter(|o| (o[k] - at[k]).abs() < near).min_by(|a, b| (a[k] - at[k]).abs().total_cmp(&(b[k] - at[k]).abs()));
            if let Some(other) = best {
                at[k] = other[k];
                guides.push(other);
            }
        }
        (at, guides.into_iter().map(|other| [other, at]).collect())
    }

    /// What a click would put down while placing: which way the view looks, where its middle goes, how big it is
    /// on the paper and at what scale.
    fn placement(&mut self, raw: P2) -> Option<(Look, P2, P2, f64)> {
        let placing = self.placing.clone()?;
        let tidy = |p: P2| [(p[0] * 2.0).round() / 2.0, (p[1] * 2.0).round() / 2.0];
        match placing.parent.as_ref().and_then(|id| self.view(id).cloned()) {
            None => {
                let size = self.extent(&placing.source, Look::Front)?;
                // At the scale of what is there, else the largest usual one that leaves room for the views around it.
                let [width, height] = self.drawing.sheet.size_mm();
                let scale = self.drawing.views.iter().find(|v| v.detail.is_none()).map(|v| v.scale).unwrap_or_else(|| [10.0, 5.0, 2.0, 1.0, 0.5, 0.2, 0.1, 0.05, 0.02, 0.01].into_iter().find(|s| size[0] * s <= width * 0.3 && size[1] * s <= height * 0.3).unwrap_or(0.01));
                Some((Look::Front, tidy(raw), [size[0] * scale, size[1] * scale], scale))
            }
            Some(parent) => {
                let (dx, dy) = (raw[0] - parent.at[0], raw[1] - parent.at[1]);
                if dx.abs().max(dy.abs()) < 4.0 {
                    return None;
                }
                // Straight across or up is the next view round; out on a diagonal is the isometric.
                let diagonal = dx.abs().min(dy.abs()) > dx.abs().max(dy.abs()) * 0.6;
                let (look, at) = if diagonal {
                    (Look::Iso, raw)
                } else if dx.abs() >= dy.abs() {
                    (parent.look.beside([dx.signum(), 0.0], self.first_angle), [raw[0], parent.at[1]])
                } else {
                    (parent.look.beside([0.0, dy.signum()], self.first_angle), [parent.at[0], raw[1]])
                };
                let size = self.extent(&placing.source, look)?;
                Some((look, tidy(at), [size[0] * parent.scale, size[1] * parent.scale], parent.scale))
            }
        }
    }

    /// The view following the pointer, and putting it down.
    fn place_tool(&mut self, ui: &mut egui::Ui, rect: Rect, painter: &egui::Painter, response: &egui::Response, pointer: Option<P2>) -> bool {
        let dropped = std::mem::take(&mut self.dropped);
        if response.dragged_by(egui::PointerButton::Primary) {
            self.pan += response.drag_delta();
        }
        // A file dragged in is over the sheet without the sheet having been hovered yet.
        let pointer = pointer.or_else(|| ui.input(|i| i.pointer.latest_pos()).filter(|p| rect.contains(*p)).map(|p| self.to_sheet(rect, p)));
        let Some(raw) = pointer else { return false };
        let Some((look, at, size, scale)) = self.placement(raw) else { return false };
        let parent = self.placing.as_ref().and_then(|p| p.parent.clone()).and_then(|id| self.view(&id).cloned());
        let (at, guides) = if parent.is_none() { self.aligned(None, at) } else { (at, vec![]) };
        let ghost = Stroke::new(1.5, theme::accent());
        let frame = Rect::from_two_pos(self.to_screen(rect, [at[0] - size[0] / 2.0, at[1] - size[1] / 2.0]), self.to_screen(rect, [at[0] + size[0] / 2.0, at[1] + size[1] / 2.0]));
        painter.rect_filled(frame, 2.0, theme::accent().gamma_multiply(0.08));
        painter.rect_stroke(frame, 2.0, ghost, egui::StrokeKind::Middle);
        painter.text(frame.center(), Align2::CENTER_CENTER, look.name(), FontId::proportional(12.0), theme::accent());
        for line in guides.iter().copied().chain(parent.iter().filter(|_| look != Look::Iso).map(|p| [p.at, at])) {
            painter.extend(egui::Shape::dashed_line(&[self.to_screen(rect, line[0]), self.to_screen(rect, line[1])], Stroke::new(1.0, theme::accent().gamma_multiply(0.7)), 5.0, 4.0));
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        if !(response.clicked() || dropped) {
            return false;
        }
        let Some(placing) = self.placing.clone() else { return false };
        self.changed();
        let id = self.fresh_id(look, false);
        let assembly = placing.source.ends_with(".assembly.json");
        self.drawing.views.push(View { id: id.clone(), source: placing.source.clone(), look, at, scale, hidden: look != Look::Iso && !assembly, cut: None, exploded: 0.0, detail: None, broken: None });
        // After the first view the pointer goes on to project the others from it.
        if placing.parent.is_none() {
            self.placing = Some(Placing { source: placing.source, parent: Some(id.clone()) });
        }
        self.selected = Some(Pick::View(id));
        self.stale = true;
        true
    }

    /// The view under a place on the sheet, with what it shows.
    fn view_under(&self, at: P2) -> Option<(View, &Shown)> {
        let id = self.page.views.iter().find(|(_, low, high)| at[0] >= low[0] && at[0] <= high[0] && at[1] >= low[1] && at[1] <= high[1]).map(|v| v.0.clone())?;
        Some((self.view(&id)?.clone(), &self.shown.get(&id)?.1))
    }

    /// The straight seen line of a view nearest a place on the sheet: its two ends on the sheet, its direction in
    /// the view's own across and up, and the view.
    fn line_under(&self, at: P2, reach: f64) -> Option<([P2; 2], P2, View)> {
        let (view, shown) = self.view_under(at)?;
        let p = &shown.projection;
        let mut best: Option<(f64, [P2; 2], P2)> = None;
        for l in p.visible.iter().chain(&p.cut) {
            let ends = [view.place(p, l[0]), view.place(p, l[1])];
            let length = gap2(ends[0], ends[1]);
            let distance = segment_distance(at, ends[0], ends[1]);
            if length > 1.0 && distance < reach && best.as_ref().is_none_or(|b| distance < b.0) {
                let model = gap2(l[0], l[1]).max(1e-12);
                best = Some((distance, ends, [(l[1][0] - l[0][0]) / model, (l[1][1] - l[0][1]) / model]));
            }
        }
        best.map(|(_, ends, direction)| (ends, direction, view))
    }

    /// A numbered balloon for every part of an assembly view, set around the outside of it.
    pub fn auto_balloons(&mut self, id: &str) -> usize {
        self.refresh();
        let (Some(view), Some((_, shown))) = (self.drawing.views.iter().find(|v| v.id == id).cloned(), self.shown.get(id)) else { return 0 };
        let p = &shown.projection;
        let middle = [(p.low[0] + p.high[0]) / 2.0, (p.low[1] + p.high[1]) / 2.0];
        let half = [(p.high[0] - p.low[0]) / 2.0 * view.scale, (p.high[1] - p.low[1]) / 2.0 * view.scale];
        let mut made = vec![];
        for (index, (_, at)) in shown.parts.iter().enumerate() {
            let off = [(at[0] - middle[0]) * view.scale, (at[1] - middle[1]) * view.scale];
            let length = (off[0] * off[0] + off[1] * off[1]).sqrt();
            let dir = if length < 1e-6 { [0.0, 1.0] } else { [off[0] / length, off[1] / length] };
            // Out to the edge of the view's box in that direction, and a little past it.
            let reach = (half[0] / dir[0].abs().max(1e-9)).min(half[1] / dir[1].abs().max(1e-9)) + 12.0;
            let mut spot = [view.at[0] + dir[0] * reach, view.at[1] + dir[1] * reach];
            // Not on top of one already placed.
            while made.iter().any(|b: &Balloon| (b.at[0] - spot[0]).hypot(b.at[1] - spot[1]) < 11.0) {
                spot = [spot[0] + dir[0] * 4.0 - dir[1] * 9.0, spot[1] + dir[1] * 4.0 + dir[0] * 9.0];
            }
            made.push(Balloon { view: id.to_string(), part: index, at: [(spot[0] * 2.0).round() / 2.0, (spot[1] * 2.0).round() / 2.0] });
        }
        let count = made.len();
        if count > 0 {
            self.changed();
            self.drawing.balloons.retain(|b| b.view != id);
            self.drawing.balloons.extend(made);
        }
        count
    }

    /// What the tool in hand wants next, for the status bar.
    pub fn hint(&self) -> &'static str {
        match (self.tool, self.clicks.len()) {
            (Tool::Select, _) => "Drag a view, dimension or note to move it; Delete removes it. Scroll to zoom, right-drag to pan.",
            (Tool::Dimension, 0) => "Click a corner, or a circle for its diameter. Esc ends.",
            (Tool::Dimension, 1) => "Click the second corner.",
            (Tool::Dimension, _) => "Move to where the dimension should stand and click.",
            (Tool::Note | Tool::Text, _) => "Click where the text goes, type, and press Enter.",
            (Tool::Balloon, _) => "Click a part in a view of an assembly, then where its number goes.",
            (Tool::Place, _) if self.placing.as_ref().is_some_and(|p| p.parent.is_none()) => "Click where the front view goes. It falls into line with views already there.",
            (Tool::Place, _) => "Move away from the view and click to project the next one: across or up for a side, out on a diagonal for the isometric. Esc when done.",
            (Tool::Angle, 0) => "Click the corner of the angle.",
            (Tool::Angle, 1) => "Click a point on one side of it.",
            (Tool::Angle, 2) => "Click a point on the other side.",
            (Tool::Angle, _) => "Move out to where the arc should stand and click.",
            (Tool::Break, 0) => "Click in a view where the stretch to leave out begins.",
            (Tool::Break, _) => "Click where it ends. Dimensions across the break still read the full size.",
            (Tool::Auxiliary, 0) => "Click a slanted edge in a view to look square at its face.",
            (Tool::Auxiliary, _) => "Click where the auxiliary view goes: the side you move to is the side it is seen from.",
            (Tool::Trim, _) => "Click the piece of a line, circle or arc to cut away, back to where it meets the others.",
            (Tool::Offset, _) => "Click a line, circle or arc on the side its copy should go. The distance is in the bar above.",
            (Tool::Mirror, 0) => "Click the first point of the line to mirror about.",
            (Tool::Mirror, 1) => "Click its second point.",
            (Tool::Mirror, _) => "Click each thing to mirror. Esc when done.",
            (Tool::Detail, 0) => "Click the spot in a view to show larger.",
            (Tool::Detail, 1) => "Move out to set how much of it the detail takes in, and click.",
            (Tool::Detail, _) => "Click where the detail view goes.",
            (Tool::Line, 0) | (Tool::Rectangle, 0) => "Click the first point. It snaps to ends, middles, centres and the 5 mm grid; Esc ends.",
            (Tool::Line, _) => "Click the next point, or type a length and press Enter. The line keeps going until Esc.",
            (Tool::Rectangle, _) => "Click the opposite corner, or type width and height (40x25) and press Enter.",
            (Tool::Circle, 0) | (Tool::Arc, 0) => "Click the centre.",
            (Tool::Circle, _) => "Click a point on the circle, or type its diameter and press Enter.",
            (Tool::Arc, 1) => "Click where the arc starts.",
            (Tool::Arc, _) => "Click where it ends; it runs anticlockwise.",
        }
    }

    /// Measure a view's overall width and height, and its first circle: a start to dimension from.
    pub fn overall_dimensions(&mut self, id: &str) {
        self.refresh();
        let Some((_, shown)) = self.shown.get(id) else { return };
        let p = &shown.projection;
        // The extremes of the outline, as points of the model: a cylinder's side has no corner to pick.
        let Some(look) = self.drawing.views.iter().find(|v| v.id == id).map(|v| v.look) else { return };
        let (right, up, _) = look.basis();
        let model = |q: P2| [right[0] * q[0] + up[0] * q[1], right[1] * q[0] + up[1] * q[1], right[2] * q[0] + up[2] * q[1]];
        if p.visible.is_empty() {
            return;
        }
        let (bottom_left, bottom_right, top_right) = (model(p.low), model([p.high[0], p.low[1]]), model(p.high));
        let circle = p.circles.first().map(|c| (c.2, c.3));
        self.changed();
        self.drawing.dimensions.push(Dimension { view: Some(id.to_string()), a: bottom_left, b: bottom_right, kind: DimKind::Horizontal, offset: -10.0, ..Default::default() });
        self.drawing.dimensions.push(Dimension { view: Some(id.to_string()), a: bottom_right, b: top_right, kind: DimKind::Vertical, offset: 10.0, ..Default::default() });
        if let Some((centre, rim)) = circle {
            self.drawing.dimensions.push(Dimension { view: Some(id.to_string()), a: centre, b: rim, kind: DimKind::Diameter, offset: 8.0, ..Default::default() });
        }
    }

    /// Front, top, right and isometric views of the file in hand, at the largest usual scale that fits the sheet.
    pub fn standard_views(&mut self) {
        let source = self.of.clone();
        let (Some(front), Some(top), Some(right), Some(iso)) = (self.extent(&source, Look::Front), self.extent(&source, Look::Top), self.extent(&source, Look::Right), self.extent(&source, Look::Iso)) else { return };
        self.changed();
        let [width, height] = self.drawing.sheet.size_mm();
        // The space inside the border, above the title block, with room between views for dimensions.
        let (room_w, room_h, between) = (width - 50.0, height - 75.0, 30.0);
        let need = |s: f64| ((front[0] + right[0] + iso[0]) * s + 2.0 * between, (front[1] + top[1]) * s + between);
        let scale = [10.0, 5.0, 2.0, 1.0, 0.5, 0.2, 0.1, 0.05, 0.02, 0.01].into_iter().find(|s| need(*s).0 <= room_w && need(*s).1 <= room_h).unwrap_or(0.01);
        let (w, h) = need(scale);
        let (left, bottom) = (25.0 + (room_w - w) / 2.0, 50.0 + (room_h - h) / 2.0);
        // In first-angle projection the top view goes below the front view and the right view to its left;
        // in third-angle, above and to the right.
        let (front_x, side_x) = if self.first_angle { (left + right[0] * scale + between + front[0] * scale / 2.0, left + right[0] * scale / 2.0) } else { (left + front[0] * scale / 2.0, left + front[0] * scale + between + right[0] * scale / 2.0) };
        let (front_y, top_y) = if self.first_angle { (bottom + top[1] * scale + between + front[1] * scale / 2.0, bottom + top[1] * scale / 2.0) } else { (bottom + front[1] * scale / 2.0, bottom + front[1] * scale + between + top[1] * scale / 2.0) };
        let iso_x = left + (front[0] + right[0]) * scale + 2.0 * between + iso[0] * scale / 2.0;
        let assembly = source.ends_with(".assembly.json");
        for (look, at) in [(Look::Front, [front_x, front_y]), (Look::Top, [front_x, top_y]), (Look::Right, [side_x, front_y]), (Look::Iso, [iso_x, front_y])] {
            let id = self.fresh_id(look, false);
            self.drawing.views.push(View { id, source: source.clone(), look, at, scale, hidden: look != Look::Iso && !assembly, cut: None, exploded: 0.0, detail: None, broken: None });
        }
        self.stale = true;
    }

    // --- the sheet in the window ---------------------------------------------------

    fn to_screen(&self, rect: Rect, at: P2) -> Pos2 {
        let middle = rect.center() + self.pan;
        Pos2::new(middle.x + (at[0] as f32 - self.page.width as f32 / 2.0) * self.zoom, middle.y - (at[1] as f32 - self.page.height as f32 / 2.0) * self.zoom)
    }

    fn to_sheet(&self, rect: Rect, at: Pos2) -> P2 {
        let middle = rect.center() + self.pan;
        [((at.x - middle.x) / self.zoom) as f64 + self.page.width / 2.0, ((middle.y - at.y) / self.zoom) as f64 + self.page.height / 2.0]
    }

    /// Show the whole sheet.
    pub fn fit(&mut self) {
        self.fitted = false;
    }

    /// The nearest thing worth snapping to within reach of a place on the sheet.
    fn snap(&self, at: P2, reach: f64) -> Option<Snap> {
        let mut best: Option<(f64, Snap)> = None;
        let mut offer = |distance: f64, snap: Snap| {
            if distance < reach && best.as_ref().is_none_or(|b| distance < b.0) {
                best = Some((distance, snap));
            }
        };
        let gap = |a: P2, b: P2| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
        for view in &self.drawing.views {
            let Some((_, shown)) = self.shown.get(&view.id) else { continue };
            for (_, model) in &shown.projection.corners {
                let on = drawing::on_sheet(view, &shown.projection, *model);
                offer(gap(at, on), Snap { at: on, view: Some(view.id.clone()), model: *model, circle: None });
            }
            for (_, radius, centre, rim) in &shown.projection.circles {
                let on = drawing::on_sheet(view, &shown.projection, *centre);
                // The centre, or anywhere on the circle itself.
                offer(gap(at, on), Snap { at: on, view: Some(view.id.clone()), model: *centre, circle: Some((*centre, *rim)) });
                let off = (gap(at, on) - radius * view.scale).abs();
                offer(off + 0.01, Snap { at: on, view: Some(view.id.clone()), model: *centre, circle: Some((*centre, *rim)) });
            }
        }
        // What is drawn on the sheet: ends, middles and centres.
        for entity in &self.drawing.draft {
            let sheet = |p: P2| Snap { at: p, view: None, model: [p[0], p[1], 0.0], circle: None };
            match entity {
                Entity::Line { a, b, .. } => {
                    for p in [*a, *b, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]] {
                        offer(gap(at, p), sheet(p));
                    }
                }
                Entity::Circle { center, radius, .. } | Entity::Arc { center, radius, .. } => {
                    let rim = [center[0] + radius, center[1], 0.0];
                    let whole = matches!(entity, Entity::Circle { .. });
                    offer(gap(at, *center), Snap { circle: whole.then_some(([center[0], center[1], 0.0], rim)), ..sheet(*center) });
                    if whole {
                        offer((gap(at, *center) - radius).abs() + 0.01, Snap { circle: Some(([center[0], center[1], 0.0], rim)), ..sheet(*center) });
                    }
                }
                Entity::Text { .. } => {}
            }
        }
        best.map(|b| b.1)
    }

    /// What is under a place on the sheet, to select it.
    fn pick(&self, at: P2, reach: f64) -> Option<Pick> {
        let gap = |a: P2, b: P2| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
        let near_line = |a: P2, b: P2| {
            let (ab, ap) = ([b[0] - a[0], b[1] - a[1]], [at[0] - a[0], at[1] - a[1]]);
            let len2 = ab[0] * ab[0] + ab[1] * ab[1];
            let t = if len2 < 1e-12 { 0.0 } else { ((ap[0] * ab[0] + ap[1] * ab[1]) / len2).clamp(0.0, 1.0) };
            gap(at, [a[0] + ab[0] * t, a[1] + ab[1] * t])
        };
        for (i, balloon) in self.drawing.balloons.iter().enumerate() {
            if gap(at, balloon.at) < 4.5 {
                return Some(Pick::Balloon(i));
            }
        }
        for (i, note) in self.drawing.notes.iter().enumerate() {
            let lines = note.text.lines().count().max(1) as f64;
            let width = note.text.lines().map(|l| drawing::text_width(l, note.size)).fold(10.0, f64::max);
            if at[0] >= note.at[0] - 1.0 && at[0] <= note.at[0] + width + 1.0 && at[1] <= note.at[1] + note.size * 1.2 && at[1] >= note.at[1] - note.size * 1.4 * (lines - 1.0) - 1.5 {
                return Some(Pick::Note(i));
            }
        }
        for (i, dimension) in self.drawing.dimensions.iter().enumerate() {
            if let Some((a, b, line)) = self.dimension_line(dimension) {
                if near_line(line[0], line[1]) < reach.max(2.5) {
                    return Some(Pick::Dimension(i));
                }
                let _ = (a, b);
            }
        }
        for (i, entity) in self.drawing.draft.iter().enumerate() {
            let hit = match entity {
                Entity::Line { a, b, .. } => near_line(*a, *b) < reach,
                Entity::Circle { center, radius, .. } | Entity::Arc { center, radius, .. } => (gap(at, *center) - radius).abs() < reach,
                Entity::Text { at: p, text, size } => at[0] >= p[0] - 1.0 && at[0] <= p[0] + drawing::text_width(text, *size) + 1.0 && at[1] >= p[1] - 1.0 && at[1] <= p[1] + size * 1.2,
            };
            if hit {
                return Some(Pick::Entity(i));
            }
        }
        if let Some(corner) = self.drawing.parts_list {
            if at[0] <= corner[0] && at[0] >= corner[0] - 96.0 && at[1] <= corner[1] && at[1] >= corner[1] - 6.0 {
                return Some(Pick::PartsList);
            }
        }
        self.page.views.iter().find(|(_, low, high)| at[0] >= low[0] - 3.0 && at[0] <= high[0] + 3.0 && at[1] >= low[1] - 3.0 && at[1] <= high[1] + 3.0).map(|v| Pick::View(v.0.clone()))
    }

    /// The two points a dimension measures between, on the sheet, and its dimension line.
    fn dimension_line(&self, dimension: &Dimension) -> Option<(P2, P2, [P2; 2])> {
        let (a, b) = match &dimension.view {
            None => ([dimension.a[0], dimension.a[1]], [dimension.b[0], dimension.b[1]]),
            Some(id) => {
                let (view, (_, shown)) = (self.view(id)?, self.shown.get(id)?);
                (drawing::on_sheet(view, &shown.projection, dimension.a), drawing::on_sheet(view, &shown.projection, dimension.b))
            }
        };
        let line = match dimension.kind {
            DimKind::Angle => {
                // The arc, as its chord: near enough to pick it by.
                let c = match (&dimension.view, dimension.c?) {
                    (None, c) => [c[0], c[1]],
                    (Some(id), c) => drawing::on_sheet(self.view(id)?, &self.shown.get(id)?.1.projection, c),
                };
                let (from, to) = drawing::angle_span(a, b, c);
                let radius = dimension.offset.abs().max(4.0);
                let on = |degrees: f64| [a[0] + radius * degrees.to_radians().cos(), a[1] + radius * degrees.to_radians().sin()];
                [on(from), on(to)]
            }
            DimKind::Diameter | DimKind::Radius => {
                let r = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt().max(1e-9);
                let out = [(b[0] - a[0]) / r, (b[1] - a[1]) / r];
                let reach = dimension.offset.abs().max(4.0);
                [b, [b[0] + out[0] * reach, b[1] + out[1] * reach]]
            }
            kind => {
                let (_, out) = Self::directions(kind, a, b);
                let reach = |p: P2| p[0] * out[0] + p[1] * out[1];
                let level = if dimension.offset >= 0.0 { reach(a).max(reach(b)) + dimension.offset } else { reach(a).min(reach(b)) + dimension.offset };
                let foot = |p: P2| [p[0] + out[0] * (level - reach(p)), p[1] + out[1] * (level - reach(p))];
                [foot(a), foot(b)]
            }
        };
        Some((a, b, line))
    }

    /// The way a dimension measures, and the way its line is pushed out from the points.
    fn directions(kind: DimKind, a: P2, b: P2) -> (P2, P2) {
        let along: P2 = match kind {
            DimKind::Horizontal => [1.0, 0.0],
            DimKind::Vertical => [0.0, 1.0],
            _ => {
                let l = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt().max(1e-9);
                [(b[0] - a[0]) / l, (b[1] - a[1]) / l]
            }
        };
        (along, if kind == DimKind::Vertical { [1.0, 0.0] } else { [-along[1], along[0]] })
    }

    /// Which kind of dimension is meant, and how far off, from where the pointer is beside the two points.
    fn placed(a: P2, b: P2, at: P2) -> (DimKind, f64) {
        let (low, high) = ([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]);
        let between_x = at[0] > low[0] && at[0] < high[0];
        let between_y = at[1] > low[1] && at[1] < high[1];
        let level = (a[1] - b[1]).abs() < 1e-6;
        let upright = (a[0] - b[0]).abs() < 1e-6;
        let kind = if level || (between_x && !between_y && !upright) {
            DimKind::Horizontal
        } else if upright || (between_y && !between_x) {
            DimKind::Vertical
        } else {
            DimKind::Aligned
        };
        let (_, out) = Self::directions(kind, a, b);
        let reach = |p: P2| p[0] * out[0] + p[1] * out[1];
        let (near, far) = (reach(a).min(reach(b)), reach(a).max(reach(b)));
        let offset = if reach(at) >= (near + far) / 2.0 { (reach(at) - far).max(4.0) } else { (reach(at) - near).min(-4.0) };
        (kind, (offset * 2.0).round() / 2.0)
    }

    /// Draw the sheet and take what the pointer does. Returns whether the drawing changed.
    pub fn canvas(&mut self, ui: &mut egui::Ui) -> bool {
        self.refresh();
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, theme::viewport());
        if !self.fitted && rect.width() > 50.0 {
            self.zoom = ((rect.width() - 40.0) / self.page.width as f32).min((rect.height() - 40.0) / self.page.height as f32).max(0.05);
            self.pan = Vec2::ZERO;
            self.fitted = true;
        }
        let before = self.undo.len();

        // Moving about: the wheel zooms on the pointer, a right or middle drag (or a drag on nothing) slides the sheet.
        if response.hovered() {
            let (scroll, pinch, hover) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
            let factor = pinch * (scroll.y * 0.004).exp();
            if (factor - 1.0).abs() > 1e-4 {
                if let Some(p) = hover {
                    let under = self.to_sheet(rect, p);
                    self.zoom = (self.zoom * factor).clamp(0.05, 60.0);
                    let now = self.to_screen(rect, under);
                    self.pan += p - now;
                }
            }
        }
        if response.dragged_by(egui::PointerButton::Secondary) || response.dragged_by(egui::PointerButton::Middle) {
            self.pan += response.drag_delta();
        }

        // The paper.
        let paper = Rect::from_two_pos(self.to_screen(rect, [0.0, 0.0]), self.to_screen(rect, [self.page.width, self.page.height]));
        painter.rect_filled(paper.translate(Vec2::splat(3.0)), 0.0, Color32::from_black_alpha(40));
        painter.rect_filled(paper, 0.0, Color32::from_rgb(252, 252, 250));
        let ink = Color32::from_rgb(20, 22, 26);
        let pointer = response.hover_pos().map(|p| self.to_sheet(rect, p));
        let reach = (7.0 / self.zoom) as f64;
        let snapped = pointer.and_then(|p| self.snap(p, reach));

        // The selected view, and the one under the pointer, in a light frame.
        let hovered = pointer.filter(|_| self.tool == Tool::Select && self.dragging.is_none()).and_then(|p| self.pick(p, reach));
        for (pick, color) in [(self.selected.clone(), theme::accent()), (hovered.clone().filter(|h| Some(h) != self.selected.as_ref()), theme::select())].into_iter().filter_map(|(p, c)| p.map(|p| (p, c))) {
            if let Pick::View(id) = &pick {
                if let Some((_, low, high)) = self.page.views.iter().find(|v| &v.0 == id) {
                    let frame = Rect::from_two_pos(self.to_screen(rect, [low[0] - 3.0, low[1] - 3.0]), self.to_screen(rect, [high[0] + 3.0, high[1] + 3.0]));
                    painter.rect_stroke(frame, 2.0, Stroke::new(1.0, color.gamma_multiply(0.7)), egui::StrokeKind::Middle);
                }
            }
        }

        // Every mark of the page.
        for mark in &self.page.marks {
            match mark {
                Mark::Line { a, b, stroke } => {
                    let pen = Stroke::new((stroke.width() as f32 * self.zoom).max(0.6), ink);
                    let (a, b) = (self.to_screen(rect, *a), self.to_screen(rect, *b));
                    match stroke.dashes() {
                        [] => drop(painter.line_segment([a, b], pen)),
                        dashes => {
                            let lengths: Vec<f32> = dashes.iter().map(|d| *d as f32 * self.zoom).collect();
                            let (on, off): (Vec<f32>, Vec<f32>) = (lengths.iter().step_by(2).copied().collect(), lengths.iter().skip(1).step_by(2).copied().collect());
                            painter.extend(egui::Shape::dashed_line_with_offset(&[a, b], pen, &on, &off, 0.0));
                        }
                    }
                }
                Mark::Circle { center, radius, stroke } => {
                    painter.circle_stroke(self.to_screen(rect, *center), *radius as f32 * self.zoom, Stroke::new((stroke.width() as f32 * self.zoom).max(0.6), ink));
                }
                Mark::Arc { center, radius, from, to, stroke } => {
                    let sweep = if to > from { to - from } else { to - from + 360.0 };
                    let steps = ((sweep / 4.0).ceil() as usize).max(2);
                    let points: Vec<Pos2> = (0..=steps).map(|k| (from + sweep * k as f64 / steps as f64).to_radians()).map(|a| self.to_screen(rect, [center[0] + radius * a.cos(), center[1] + radius * a.sin()])).collect();
                    painter.add(egui::Shape::line(points, Stroke::new((stroke.width() as f32 * self.zoom).max(0.6), ink)));
                }
                Mark::Arrow { tip, along } => {
                    let back = [tip[0] - along[0] * 2.6, tip[1] - along[1] * 2.6];
                    let corners = vec![self.to_screen(rect, *tip), self.to_screen(rect, [back[0] - along[1] * 0.5, back[1] + along[0] * 0.5]), self.to_screen(rect, [back[0] + along[1] * 0.5, back[1] - along[0] * 0.5])];
                    painter.add(egui::Shape::convex_polygon(corners, ink, Stroke::NONE));
                }
                Mark::Text { at, text, size, anchor } => {
                    let px = *size as f32 * 1.35 * self.zoom;
                    if px >= 3.0 {
                        let align = match anchor {
                            Anchor::Left => Align2::LEFT_BOTTOM,
                            Anchor::Middle => Align2::CENTER_BOTTOM,
                            Anchor::Right => Align2::RIGHT_BOTTOM,
                        };
                        // The words stand on their line: egui's box reaches a little below it.
                        painter.text(self.to_screen(rect, *at) + egui::vec2(0.0, px * 0.22), align, text, FontId::proportional(px), ink);
                    }
                }
            }
        }

        // What is selected, picked out.
        let mark_at = |at: P2, color: Color32| {
            painter.circle_filled(self.to_screen(rect, at), 4.0, color);
        };
        match &self.selected {
            Some(Pick::Dimension(i)) => {
                if let Some((_, _, line)) = self.drawing.dimensions.get(*i).and_then(|d| self.dimension_line(d)) {
                    painter.line_segment([self.to_screen(rect, line[0]), self.to_screen(rect, line[1])], Stroke::new(2.5, theme::accent().gamma_multiply(0.6)));
                }
            }
            Some(Pick::Note(i)) => drop(self.drawing.notes.get(*i).map(|n| mark_at(n.at, theme::accent()))),
            Some(Pick::Balloon(i)) => drop(self.drawing.balloons.get(*i).map(|b| painter.circle_stroke(self.to_screen(rect, b.at), 4.0 * self.zoom + 2.0, Stroke::new(1.5, theme::accent())))),
            Some(Pick::Entity(i)) => match self.drawing.draft.get(*i) {
                Some(Entity::Line { a, b, .. }) => {
                    mark_at(*a, theme::accent());
                    mark_at(*b, theme::accent());
                }
                Some(Entity::Circle { center, .. } | Entity::Arc { center, .. }) => mark_at(*center, theme::accent()),
                Some(Entity::Text { at, .. }) => mark_at(*at, theme::accent()),
                None => {}
            },
            Some(Pick::PartsList) => drop(self.drawing.parts_list.map(|c| mark_at(c, theme::accent()))),
            _ => {}
        }

        // The tool in hand.
        let changed = match self.tool {
            Tool::Select => self.select_tool(ui, rect, &response, pointer, reach),
            Tool::Place => self.place_tool(ui, rect, &painter, &response, pointer),
            Tool::Trim | Tool::Offset | Tool::Mirror => self.edit_tool(ui, rect, &painter, &response, pointer, snapped, reach),
            _ => self.draw_tool(ui, rect, &painter, &response, pointer, snapped, reach),
        };
        for guide in &self.guides {
            painter.extend(egui::Shape::dashed_line(&[self.to_screen(rect, guide[0]), self.to_screen(rect, guide[1])], Stroke::new(1.0, theme::accent()), 5.0, 4.0));
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) && self.typing.is_none() {
            if self.clicks.is_empty() || self.tool == Tool::Place {
                self.tool = Tool::Select;
                self.placing = None;
            }
            self.clicks.clear();
            self.typed.clear();
        }
        if self.tool != Tool::Place {
            self.placing = None;
        }
        self.type_text(ui, rect);

        // What could not be shown.
        if !self.page.problems.is_empty() {
            let text = self.page.problems.join("\n");
            let at = rect.left_top() + egui::vec2(12.0, 12.0);
            let galley = painter.layout(format!("{}  {text}", icon::WARNING), FontId::proportional(12.5), theme::bad(), rect.width() - 40.0);
            painter.rect_filled(Rect::from_min_size(at - egui::vec2(6.0, 4.0), galley.size() + egui::vec2(12.0, 8.0)), 6.0, theme::raised());
            painter.galley(at, galley, theme::bad());
        }
        changed || self.undo.len() != before
    }

    /// Selecting, moving and deleting.
    fn select_tool(&mut self, ui: &mut egui::Ui, rect: Rect, response: &egui::Response, pointer: Option<P2>, reach: f64) -> bool {
        let mut changed = false;
        if response.clicked() {
            self.selected = pointer.and_then(|p| self.pick(p, reach));
        }
        if response.double_clicked() {
            // Words are changed by double-clicking them.
            match self.selected.clone() {
                Some(Pick::Note(i)) => self.typing = self.drawing.notes.get(i).map(|n| (Pick::Note(i), n.text.clone())),
                Some(Pick::Entity(i)) => {
                    if let Some(Entity::Text { text, .. }) = self.drawing.draft.get(i) {
                        self.typing = Some((Pick::Entity(i), text.clone()));
                    }
                }
                _ => {}
            }
        }
        if response.drag_started_by(egui::PointerButton::Primary) {
            let from = ui.input(|i| i.pointer.press_origin()).map(|p| self.to_sheet(rect, p));
            self.dragging = from.and_then(|p| self.pick(p, reach));
            if let Some(pick) = self.dragging.clone() {
                if let (Pick::View(id), Some(from)) = (&pick, from) {
                    let at = self.view(id).map_or(from, |v| v.at);
                    self.grab = [at[0] - from[0], at[1] - from[1]];
                }
                self.selected = Some(pick);
                self.changed();
            }
        }
        if response.dragged_by(egui::PointerButton::Primary) {
            let by = response.drag_delta() / self.zoom;
            let by = [by.x as f64, -by.y as f64];
            match self.dragging.clone() {
                None => self.pan += response.drag_delta(),
                Some(pick) => {
                    let step = |p: &mut P2| *p = [p[0] + by[0], p[1] + by[1]];
                    match pick {
                        Pick::View(id) => {
                            // It follows the pointer, and falls into line with the other views when it is nearly
                            // level with one or straight above it. Alt lets it sit anywhere.
                            if let Some(p) = pointer {
                                let free = [p[0] + self.grab[0], p[1] + self.grab[1]];
                                let (at, guides) = if ui.input(|i| i.modifiers.alt) { (free, vec![]) } else { self.aligned(Some(&id), free) };
                                self.guides = guides;
                                if let Some(view) = self.drawing.views.iter_mut().find(|v| v.id == id) {
                                    view.at = at;
                                }
                            }
                        }
                        Pick::Note(i) => drop(self.drawing.notes.get_mut(i).map(|n| step(&mut n.at))),
                        Pick::Balloon(i) => drop(self.drawing.balloons.get_mut(i).map(|b| step(&mut b.at))),
                        Pick::PartsList => drop(self.drawing.parts_list.as_mut().map(step)),
                        Pick::Dimension(i) => {
                            // Its line follows the pointer; the points it measures stay.
                            if let (Some(at), Some((a, b, _))) = (pointer, self.drawing.dimensions.get(i).and_then(|d| self.dimension_line(d))) {
                                let dimension = &mut self.drawing.dimensions[i];
                                match dimension.kind {
                                    DimKind::Angle => dimension.offset = ((at[0] - a[0]).hypot(at[1] - a[1])).max(4.0),
                                    DimKind::Diameter | DimKind::Radius => dimension.offset = (((at[0] - a[0]).powi(2) + (at[1] - a[1]).powi(2)).sqrt() - ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt()).max(4.0),
                                    kind => {
                                        let (_, out) = Self::directions(kind, a, b);
                                        let reach = |p: P2| p[0] * out[0] + p[1] * out[1];
                                        let (near, far) = (reach(a).min(reach(b)), reach(a).max(reach(b)));
                                        dimension.offset = if reach(at) >= (near + far) / 2.0 { (reach(at) - far).max(4.0) } else { (reach(at) - near).min(-4.0) };
                                    }
                                }
                            }
                        }
                        Pick::Entity(i) => match self.drawing.draft.get_mut(i) {
                            Some(Entity::Line { a, b, .. }) => {
                                step(a);
                                step(b);
                            }
                            Some(Entity::Circle { center, .. } | Entity::Arc { center, .. }) => step(center),
                            Some(Entity::Text { at, .. }) => step(at),
                            None => {}
                        },
                    }
                    self.stale = true;
                    changed = true;
                }
            }
        }
        if response.drag_stopped() {
            // Views and words come to rest on whole half millimetres.
            let tidy = |p: &mut P2| *p = [(p[0] * 2.0).round() / 2.0, (p[1] * 2.0).round() / 2.0];
            self.guides.clear();
            match self.dragging.take() {
                // A view in line with another stays exactly in line; only a free one is tidied.
                Some(Pick::View(id)) => {
                    let others: Vec<P2> = self.drawing.views.iter().filter(|v| v.id != id).map(|v| v.at).collect();
                    if let Some(view) = self.drawing.views.iter_mut().find(|v| v.id == id) {
                        for k in 0..2 {
                            if !others.iter().any(|o| o[k] == view.at[k]) {
                                view.at[k] = (view.at[k] * 2.0).round() / 2.0;
                            }
                        }
                    }
                }
                Some(Pick::Note(i)) => drop(self.drawing.notes.get_mut(i).map(|n| tidy(&mut n.at))),
                _ => {}
            }
            self.stale = true;
        }
        let typing = ui.ctx().memory(|m| m.focused().is_some());
        if !typing && self.typing.is_none() && ui.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)) {
            changed |= self.delete_selected();
        }
        if self.dragging.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        changed
    }

    /// Take out what is selected. A view takes its dimensions and balloons with it.
    pub fn delete_selected(&mut self) -> bool {
        let Some(pick) = self.selected.take() else { return false };
        self.changed();
        match pick {
            Pick::View(id) => {
                self.drawing.views.retain(|v| v.id != id);
                self.drawing.dimensions.retain(|d| d.view.as_deref() != Some(id.as_str()));
                self.drawing.balloons.retain(|b| b.view != id);
            }
            Pick::Dimension(i) if i < self.drawing.dimensions.len() => drop(self.drawing.dimensions.remove(i)),
            Pick::Note(i) if i < self.drawing.notes.len() => drop(self.drawing.notes.remove(i)),
            Pick::Balloon(i) if i < self.drawing.balloons.len() => drop(self.drawing.balloons.remove(i)),
            Pick::Entity(i) if i < self.drawing.draft.len() => drop(self.drawing.draft.remove(i)),
            Pick::PartsList => self.drawing.parts_list = None,
            _ => {}
        }
        true
    }

    /// The tools that put something on the sheet: each click is a point, and enough points make the thing.
    #[allow(clippy::too_many_arguments)]
    fn draw_tool(&mut self, ui: &mut egui::Ui, rect: Rect, painter: &egui::Painter, response: &egui::Response, pointer: Option<P2>, snapped: Option<Snap>, reach: f64) -> bool {
        if response.dragged_by(egui::PointerButton::Primary) && self.clicks.is_empty() {
            self.pan += response.drag_delta();
        }
        let Some(raw) = pointer else { return false };
        // Where this click would land: on something worth snapping to, else level or upright with the last point, else on a half millimetre.
        let drafting = matches!(self.tool, Tool::Line | Tool::Rectangle | Tool::Circle | Tool::Arc);
        let mut here = snapped.clone().unwrap_or(Snap { at: [(raw[0] * 2.0).round() / 2.0, (raw[1] * 2.0).round() / 2.0], view: None, model: [0.0; 3], circle: None });
        if let (true, None, Some(last)) = (self.tool == Tool::Line, &snapped, self.clicks.last()) {
            let (dx, dy) = (here.at[0] - last.at[0], here.at[1] - last.at[1]);
            if dy.abs() < dx.abs() * 0.05 {
                here.at[1] = last.at[1];
            } else if dx.abs() < dy.abs() * 0.05 {
                here.at[0] = last.at[0];
            }
        }
        // A size typed while a line, rectangle or circle is being pulled out makes it exactly that big.
        let mut enter = false;
        if matches!(self.tool, Tool::Line | Tool::Rectangle | Tool::Circle) && !self.clicks.is_empty() && self.typing.is_none() {
            let typed = &mut self.typed;
            ui.input(|i| {
                for event in &i.events {
                    match event {
                        egui::Event::Text(text) => typed.extend(text.chars().filter(|c| c.is_ascii_digit() || ".,x ".contains(*c))),
                        egui::Event::Key { key: egui::Key::Backspace, pressed: true, .. } => drop(typed.pop()),
                        egui::Event::Key { key: egui::Key::Enter, pressed: true, .. } => enter = true,
                        _ => {}
                    }
                }
            });
            let sizes: Vec<f64> = self.typed.replace(',', ".").split(['x', ' ']).filter_map(|s| s.trim().parse::<f64>().ok()).filter(|v| *v > 0.0).collect();
            if let (Some(from), Some(size)) = (self.clicks.last().map(|c| c.at), sizes.first().copied()) {
                let (dx, dy) = (here.at[0] - from[0], here.at[1] - from[1]);
                let far = dx.hypot(dy);
                let way = if far < 1e-9 { [1.0, 0.0] } else { [dx / far, dy / far] };
                here.at = match self.tool {
                    Tool::Line => [from[0] + way[0] * size, from[1] + way[1] * size],
                    Tool::Circle => [from[0] + way[0] * size / 2.0, from[1] + way[1] * size / 2.0],
                    _ => [from[0] + size * if dx < 0.0 { -1.0 } else { 1.0 }, sizes.get(1).map_or(here.at[1], |h| from[1] + h * if dy < 0.0 { -1.0 } else { 1.0 })],
                };
                here.view = None;
            }
            enter &= !sizes.is_empty();
        } else {
            self.typed.clear();
        }
        let exact = !self.typed.is_empty();
        if here.view.is_none() {
            here.model = [here.at[0], here.at[1], 0.0];
        }
        let hovered_line = (self.tool == Tool::Auxiliary && self.clicks.is_empty()).then(|| self.line_under(raw, reach * 1.5)).flatten();
        let band = match (self.tool, self.clicks.as_slice()) {
            (Tool::Break, [first]) => self.page.views.iter().find(|v| Some(&v.0) == first.view.as_ref()).map(|v| (v.1, v.2)),
            _ => None,
        };
        let screen = |p: P2| self.to_screen(rect, p);
        let ghost = Stroke::new(1.5, theme::accent());
        if snapped.is_some() {
            painter.circle_stroke(screen(here.at), 5.0, Stroke::new(1.5, theme::select()));
        }
        let length = |a: P2, b: P2| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
        let say = |at: P2, text: String| {
            painter.text(screen(at) + egui::vec2(10.0, -10.0), Align2::LEFT_BOTTOM, text, FontId::proportional(12.0), theme::accent());
        };
        // What the next click would make, drawn lightly.
        match (self.tool, self.clicks.as_slice()) {
            (Tool::Line, [.., last]) => {
                painter.line_segment([screen(last.at), screen(here.at)], ghost);
                say(here.at, format!("{:.1} mm", length(last.at, here.at)));
            }
            (Tool::Rectangle, [first]) => {
                painter.rect_stroke(Rect::from_two_pos(screen(first.at), screen(here.at)), 0.0, ghost, egui::StrokeKind::Middle);
                say(here.at, format!("{:.1} × {:.1} mm", (here.at[0] - first.at[0]).abs(), (here.at[1] - first.at[1]).abs()));
            }
            (Tool::Circle, [centre]) => {
                painter.circle_stroke(screen(centre.at), length(centre.at, here.at) as f32 * self.zoom, ghost);
                say(here.at, format!("Ø{:.1} mm", 2.0 * length(centre.at, here.at)));
            }
            (Tool::Arc, [centre]) => drop(painter.line_segment([screen(centre.at), screen(here.at)], ghost)),
            (Tool::Arc, [centre, start]) => {
                let radius = length(centre.at, start.at);
                let angle = |p: P2| (p[1] - centre.at[1]).atan2(p[0] - centre.at[0]).to_degrees();
                let (from, to) = (angle(start.at), angle(here.at));
                let sweep = if to > from { to - from } else { to - from + 360.0 };
                let points: Vec<Pos2> = (0..=40).map(|k| (from + sweep * k as f64 / 40.0).to_radians()).map(|a| screen([centre.at[0] + radius * a.cos(), centre.at[1] + radius * a.sin()])).collect();
                painter.add(egui::Shape::line(points, ghost));
            }
            (Tool::Dimension, [first]) if first.circle.is_none() => drop(painter.line_segment([screen(first.at), screen(here.at)], Stroke::new(1.0, theme::accent().gamma_multiply(0.5)))),
            (Tool::Dimension, [first, second]) => {
                let (kind, offset) = Self::placed(first.at, second.at, raw);
                let (_, out) = Self::directions(kind, first.at, second.at);
                let level = |p: P2| p[0] * out[0] + p[1] * out[1];
                let line = if offset >= 0.0 { level(first.at).max(level(second.at)) + offset } else { level(first.at).min(level(second.at)) + offset };
                let foot = |p: P2| [p[0] + out[0] * (line - level(p)), p[1] + out[1] * (line - level(p))];
                painter.line_segment([screen(foot(first.at)), screen(foot(second.at))], ghost);
                for p in [first.at, second.at] {
                    painter.line_segment([screen(p), screen(foot(p))], Stroke::new(1.0, theme::accent().gamma_multiply(0.6)));
                }
            }
            (Tool::Dimension, [first]) => drop(painter.line_segment([screen(first.at), screen(raw)], ghost)),
            (Tool::Balloon, [target]) => {
                painter.line_segment([screen(target.at), screen(raw)], ghost);
                painter.circle_stroke(screen(raw), 4.0 * self.zoom, ghost);
            }
            (Tool::Angle, [corner]) => drop(painter.line_segment([screen(corner.at), screen(here.at)], ghost)),
            (Tool::Angle, [corner, one]) => {
                painter.line_segment([screen(corner.at), screen(one.at)], ghost);
                painter.line_segment([screen(corner.at), screen(here.at)], ghost);
            }
            (Tool::Angle, [corner, one, other]) => {
                let (from, to) = drawing::angle_span(corner.at, one.at, other.at);
                let radius = length(corner.at, raw).max(4.0);
                let points: Vec<Pos2> = (0..=40).map(|k| (from + (to - from) * k as f64 / 40.0).to_radians()).map(|a| screen([corner.at[0] + radius * a.cos(), corner.at[1] + radius * a.sin()])).collect();
                painter.add(egui::Shape::line(points, ghost));
                say(raw, format!("{:.1}°", to - from));
            }
            (Tool::Break, [first]) => {
                if let Some((low, high)) = band {
                    // The stretch that would be left out, across the whole view.
                    let across = (raw[0] - first.at[0]).abs() >= (raw[1] - first.at[1]).abs();
                    let (a, b) = if across { ([first.at[0], low[1] - 3.0], [raw[0], high[1] + 3.0]) } else { ([low[0] - 3.0, first.at[1]], [high[0] + 3.0, raw[1]]) };
                    let strip = Rect::from_two_pos(screen(a), screen(b));
                    painter.rect_filled(strip, 0.0, theme::accent().gamma_multiply(0.15));
                    painter.rect_stroke(strip, 0.0, ghost, egui::StrokeKind::Middle);
                }
            }
            (Tool::Auxiliary, []) => {
                if let Some((ends, ..)) = &hovered_line {
                    painter.line_segment([screen(ends[0]), screen(ends[1])], Stroke::new(3.0, theme::accent()));
                }
            }
            (Tool::Auxiliary, [edge]) => {
                painter.extend(egui::Shape::dashed_line(&[screen(edge.at), screen(raw)], ghost, 5.0, 4.0));
                painter.rect_stroke(Rect::from_center_size(screen(raw), egui::vec2(60.0, 40.0)), 2.0, ghost, egui::StrokeKind::Middle);
            }
            (Tool::Detail, [centre]) => {
                painter.circle_stroke(screen(centre.at), length(centre.at, raw) as f32 * self.zoom, ghost);
            }
            (Tool::Detail, [centre, rim]) => {
                let radius = length(centre.at, rim.at);
                painter.circle_stroke(screen(centre.at), radius as f32 * self.zoom, ghost);
                painter.circle_stroke(screen(raw), radius as f32 * 2.0 * self.zoom, ghost);
            }
            _ => {}
        }
        if exact {
            say([here.at[0], here.at[1] - 14.0 / self.zoom as f64], format!("{} ⏎", self.typed.trim()));
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        if !(response.clicked() || enter) {
            return false;
        }
        let _ = (drafting, reach);
        self.typed.clear();
        let pen = self.pen;
        match (self.tool, self.clicks.clone().as_slice()) {
            (Tool::Line, [.., last]) => {
                if length(last.at, here.at) > 1e-6 {
                    self.changed();
                    self.drawing.draft.push(Entity::Line { a: last.at, b: here.at, pen });
                }
                // The next line starts where this one ended; a double click or Esc stops.
                self.clicks = if response.double_clicked() { vec![] } else { vec![here] };
            }
            (Tool::Rectangle, [first]) => {
                let (a, c) = (first.at, here.at);
                if (a[0] - c[0]).abs() > 1e-6 && (a[1] - c[1]).abs() > 1e-6 {
                    self.changed();
                    let corners = [a, [c[0], a[1]], c, [a[0], c[1]]];
                    for k in 0..4 {
                        self.drawing.draft.push(Entity::Line { a: corners[k], b: corners[(k + 1) % 4], pen });
                    }
                }
                self.clicks.clear();
            }
            (Tool::Circle, [centre]) => {
                let radius = if exact { length(centre.at, here.at) } else { (length(centre.at, here.at) * 2.0).round() / 2.0 };
                if radius > 1e-6 {
                    self.changed();
                    self.drawing.draft.push(Entity::Circle { center: centre.at, radius, pen });
                }
                self.clicks.clear();
            }
            (Tool::Arc, [centre, start]) => {
                let angle = |p: P2| (p[1] - centre.at[1]).atan2(p[0] - centre.at[0]).to_degrees();
                self.changed();
                self.drawing.draft.push(Entity::Arc { center: centre.at, radius: length(centre.at, start.at), from: angle(start.at), to: angle(here.at), pen });
                self.clicks.clear();
            }
            (Tool::Dimension, []) if snapped.is_none() => {} // a dimension starts on something
            (Tool::Dimension, [first]) if first.circle.is_some() => {
                // A circle: the second click says where its size is written.
                let (centre, rim) = first.circle.unwrap_or_default();
                let radius = ((rim[0] - centre[0]).powi(2) + (rim[1] - centre[1]).powi(2) + (rim[2] - centre[2]).powi(2)).sqrt();
                let scale = first.view.as_deref().and_then(|id| self.view(id)).map_or(1.0, |v| v.scale);
                // The point on the circle towards the pointer, so the leader leaves that way.
                let (dx, dy) = (raw[0] - first.at[0], raw[1] - first.at[1]);
                let away = (dx * dx + dy * dy).sqrt().max(1e-9);
                let b = match first.view.as_deref().and_then(|id| self.view(id)) {
                    Some(view) => {
                        let (right, up, _) = view.look.basis();
                        [0, 1, 2].map(|k| centre[k] + (right[k] * dx + up[k] * dy) / away * radius)
                    }
                    None => [centre[0] + dx / away * radius, centre[1] + dy / away * radius, 0.0],
                };
                self.changed();
                self.drawing.dimensions.push(Dimension { view: first.view.clone(), a: centre, b, kind: DimKind::Diameter, offset: ((away - radius * scale).max(4.0) * 2.0).round() / 2.0, ..Default::default() });
                self.clicks.clear();
            }
            (Tool::Dimension, [first]) => {
                // The second point must be in the same view as the first (or both on the sheet).
                if snapped.is_some() && here.view == first.view && length(first.at, here.at) > 1e-6 {
                    self.clicks.push(here);
                }
            }
            (Tool::Dimension, [first, second]) => {
                let (kind, offset) = Self::placed(first.at, second.at, raw);
                self.changed();
                self.drawing.dimensions.push(Dimension { view: first.view.clone(), a: first.model, b: second.model, kind, offset, ..Default::default() });
                self.clicks.clear();
            }
            (Tool::Note, _) => {
                self.changed();
                self.drawing.notes.push(Note { at: here.at, text: String::new(), size: 3.5 });
                self.typing = Some((Pick::Note(self.drawing.notes.len() - 1), String::new()));
                self.tool = Tool::Select;
            }
            (Tool::Text, _) => {
                self.changed();
                self.drawing.draft.push(Entity::Text { at: here.at, text: String::new(), size: 3.5 });
                self.typing = Some((Pick::Entity(self.drawing.draft.len() - 1), String::new()));
                self.tool = Tool::Select;
            }
            (Tool::Angle, []) if snapped.is_none() => {} // an angle starts on a corner
            (Tool::Angle, [first] | [first, _]) => {
                if snapped.is_some() && here.view == first.view && length(first.at, here.at) > 1e-6 {
                    self.clicks.push(here);
                }
            }
            (Tool::Angle, [corner, one, other]) => {
                self.changed();
                self.drawing.dimensions.push(Dimension { view: corner.view.clone(), a: corner.model, b: one.model, c: Some(other.model), kind: DimKind::Angle, offset: (length(corner.at, raw).max(4.0) * 2.0).round() / 2.0, ..Default::default() });
                self.clicks.clear();
            }
            (Tool::Break, []) => {
                if let Some((view, shown)) = self.view_under(raw).filter(|(v, _)| v.detail.is_none()) {
                    let q = view.unplace(&shown.projection, raw);
                    self.clicks.push(Snap { at: raw, view: Some(view.id.clone()), model: [q[0], q[1], 0.0], circle: None });
                }
            }
            (Tool::Break, [first]) => {
                let across = (raw[0] - first.at[0]).abs() >= (raw[1] - first.at[1]).abs();
                let end = first.view.as_ref().and_then(|id| Some((self.view(id)?, self.shown.get(id)?))).map(|(view, (_, shown))| view.unplace(&shown.projection, raw));
                if let Some(end) = end {
                    let k = if across { 0 } else { 1 };
                    let (from, to) = (first.model[k].min(end[k]), first.model[k].max(end[k]));
                    if to - from > 0.5 {
                        self.changed();
                        if let Some(view) = self.drawing.views.iter_mut().find(|v| Some(&v.id) == first.view.as_ref()) {
                            view.broken = Some(Break { across, from: (from * 10.0).round() / 10.0, to: (to * 10.0).round() / 10.0 });
                        }
                    }
                }
                self.clicks.clear();
                self.tool = Tool::Select;
            }
            (Tool::Auxiliary, []) => {
                if let Some((ends, direction, view)) = hovered_line {
                    self.clicks.push(Snap { at: [(ends[0][0] + ends[1][0]) / 2.0, (ends[0][1] + ends[1][1]) / 2.0], view: Some(view.id), model: [direction[0], direction[1], 0.0], circle: None });
                }
            }
            (Tool::Auxiliary, [edge]) => {
                if let Some(parent) = edge.view.as_ref().and_then(|id| self.view(id)).cloned() {
                    // Square to the edge, from the side the pointer went to (the far side, in first angle).
                    let (right, up, _) = parent.look.basis();
                    let model = |v: P2| [0, 1, 2].map(|k| right[k] * v[0] + up[k] * v[1]);
                    let along = [edge.model[0], edge.model[1]];
                    let mut out = [-along[1], along[0]];
                    if (raw[0] - edge.at[0]) * out[0] + (raw[1] - edge.at[1]) * out[1] < 0.0 {
                        out = [-out[0], -out[1]];
                    }
                    let side = if self.first_angle { -1.0 } else { 1.0 };
                    let toward = model(out).map(|c| c * side);
                    let e = model(along);
                    // Up on the paper is chosen so that the edge lies level in the new view.
                    let look = Look::facing(toward, [toward[1] * e[2] - toward[2] * e[1], toward[2] * e[0] - toward[0] * e[2], toward[0] * e[1] - toward[1] * e[0]]);
                    self.changed();
                    let id = self.fresh_id(look, false);
                    self.drawing.views.push(View { id: id.clone(), look, at: [raw[0].round(), raw[1].round()], cut: None, detail: None, broken: None, ..parent });
                    self.selected = Some(Pick::View(id));
                }
                self.clicks.clear();
                self.tool = Tool::Select;
            }
            (Tool::Detail, []) => {
                // A spot in a view that is not itself a detail.
                let found = self.page.views.iter().find(|(_, low, high)| raw[0] >= low[0] && raw[0] <= high[0] && raw[1] >= low[1] && raw[1] <= high[1]).map(|v| v.0.clone());
                if let Some((view, (_, shown))) = found.and_then(|id| Some((self.view(&id)?.clone(), self.shown.get(&id)?))).filter(|(v, _)| v.detail.is_none()) {
                    let q = view.unplace(&shown.projection, raw);
                    let (right, up, _) = view.look.basis();
                    let model = [right[0] * q[0] + up[0] * q[1], right[1] * q[0] + up[1] * q[1], right[2] * q[0] + up[2] * q[1]];
                    self.clicks.push(Snap { at: raw, view: Some(view.id.clone()), model, circle: None });
                }
            }
            (Tool::Detail, [centre]) => {
                if length(centre.at, raw) > 1.0 {
                    self.clicks.push(Snap { at: raw, view: centre.view.clone(), model: centre.model, circle: None });
                }
            }
            (Tool::Detail, [centre, rim]) => {
                if let Some(parent) = centre.view.as_ref().and_then(|id| self.view(id)).cloned() {
                    self.changed();
                    let id = (1..).map(|n| format!("detail {n}")).find(|id| self.view(id).is_none()).unwrap_or_default();
                    let radius = length(centre.at, rim.at) / parent.scale;
                    self.drawing.views.push(View { id, at: [raw[0].round(), raw[1].round()], scale: parent.scale * 2.0, detail: Some(Detail { at: centre.model, radius: (radius * 2.0).round() / 2.0 }), broken: None, ..parent });
                }
                self.clicks.clear();
                self.tool = Tool::Select;
            }
            (Tool::Balloon, []) => {
                // The part of an assembly nearest the click.
                let found = self.page.views.iter().find(|(_, low, high)| raw[0] >= low[0] && raw[0] <= high[0] && raw[1] >= low[1] && raw[1] <= high[1]).map(|v| v.0.clone());
                if let Some((view, (_, shown))) = found.and_then(|id| Some((self.view(&id)?.clone(), self.shown.get(&id)?))) {
                    let on_sheet = |q: P2| view.place(&shown.projection, q);
                    let nearest = shown.parts.iter().enumerate().map(|(i, (_, at))| (length(on_sheet(*at), raw), i, on_sheet(*at))).min_by(|a, b| a.0.total_cmp(&b.0));
                    if let Some((_, part, at)) = nearest {
                        self.clicks.push(Snap { at, view: Some(view.id.clone()), model: [part as f64, 0.0, 0.0], circle: None });
                    }
                }
            }
            (Tool::Balloon, [target]) => {
                self.changed();
                self.drawing.balloons.push(Balloon { view: target.view.clone().unwrap_or_default(), part: target.model[0] as usize, at: [(raw[0] * 2.0).round() / 2.0, (raw[1] * 2.0).round() / 2.0] });
                self.clicks.clear();
            }
            _ => self.clicks.push(here),
        }
        self.stale = true;
        true
    }

    /// Trim, offset and mirror what is drawn on the sheet.
    #[allow(clippy::too_many_arguments)]
    fn edit_tool(&mut self, ui: &mut egui::Ui, rect: Rect, painter: &egui::Painter, response: &egui::Response, pointer: Option<P2>, snapped: Option<Snap>, reach: f64) -> bool {
        if response.dragged_by(egui::PointerButton::Primary) {
            self.pan += response.drag_delta();
        }
        let Some(raw) = pointer else { return false };
        let here = snapped.map_or([(raw[0] * 2.0).round() / 2.0, (raw[1] * 2.0).round() / 2.0], |s| s.at);
        let ghost = Stroke::new(2.0, theme::accent());
        let near = self.drawing.draft.iter().enumerate().filter(|(_, e)| self.tool == Tool::Mirror || !matches!(e, Entity::Text { .. })).map(|(i, e)| (entity_distance(e, raw), i)).filter(|(d, _)| *d < reach * 1.5).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, i)| i);
        let choosing_axis = self.tool == Tool::Mirror && self.clicks.len() < 2;
        let show = |e: &Entity, stroke: Stroke| match e {
            Entity::Line { a, b, .. } => drop(painter.line_segment([self.to_screen(rect, *a), self.to_screen(rect, *b)], stroke)),
            Entity::Circle { center, radius, .. } => drop(painter.circle_stroke(self.to_screen(rect, *center), *radius as f32 * self.zoom, stroke)),
            Entity::Arc { center, radius, from, to, .. } => {
                let sweep = (to - from).rem_euclid(360.0);
                let points: Vec<Pos2> = (0..=40).map(|k| (from + sweep * k as f64 / 40.0).to_radians()).map(|a| self.to_screen(rect, [center[0] + radius * a.cos(), center[1] + radius * a.sin()])).collect();
                painter.add(egui::Shape::line(points, stroke));
            }
            Entity::Text { at, .. } => drop(painter.circle_filled(self.to_screen(rect, *at), 4.0, stroke.color)),
        };
        // What a click would do, shown first.
        let made: Vec<Entity> = match (self.tool, near.filter(|_| !choosing_axis).and_then(|i| self.drawing.draft.get(i))) {
            (Tool::Offset, Some(e)) => offset_entity(e, raw, self.offset_by).into_iter().collect(),
            (Tool::Mirror, Some(e)) => vec![mirror_entity(e, self.clicks[0].at, self.clicks[1].at)],
            (Tool::Trim, Some(e)) => {
                let others: Vec<&Entity> = self.drawing.draft.iter().enumerate().filter(|(k, _)| Some(*k) != near).map(|(_, o)| o).collect();
                show(e, Stroke::new(2.5, theme::bad()));
                trim_entity(e, raw, &others)
            }
            _ => vec![],
        };
        for e in &made {
            show(e, ghost);
        }
        if let (Tool::Mirror, [first, rest @ ..]) = (self.tool, self.clicks.as_slice()) {
            let end = rest.first().map_or(here, |s| s.at);
            painter.extend(egui::Shape::dashed_line(&[self.to_screen(rect, first.at), self.to_screen(rect, end)], Stroke::new(1.5, theme::accent()), 8.0, 4.0));
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        if !response.clicked() {
            return false;
        }
        if choosing_axis {
            if self.clicks.first().is_none_or(|f| gap2(f.at, here) > 1e-6) {
                self.clicks.push(Snap { at: here, view: None, model: [here[0], here[1], 0.0], circle: None });
            }
            return false;
        }
        let Some(index) = near else { return false };
        self.changed();
        match self.tool {
            Tool::Trim => {
                // The pieces that are left take the place of the whole.
                self.drawing.draft.splice(index..=index, made);
            }
            _ => self.drawing.draft.extend(made),
        }
        self.stale = true;
        true
    }

    /// A small box over the sheet for the words of a note being written.
    fn type_text(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let Some((pick, mut text)) = self.typing.take() else { return };
        let at = match &pick {
            Pick::Note(i) => self.drawing.notes.get(*i).map(|n| n.at),
            Pick::Entity(i) => self.drawing.draft.get(*i).and_then(|e| if let Entity::Text { at, .. } = e { Some(*at) } else { None }),
            _ => None,
        };
        let Some(at) = at else { return };
        let mut done = false;
        let lines = matches!(pick, Pick::Note(_));
        egui::Area::new(egui::Id::unique("drawing text")).order(egui::Order::Foreground).fixed_pos(self.to_screen(rect, at) + egui::vec2(-4.0, -22.0)).show(ui.ctx(), |ui| {
            egui::Frame::new().fill(theme::raised()).stroke(Stroke::new(1.0, theme::accent())).corner_radius(4).inner_margin(4).show(ui, |ui| {
                let field = if lines { egui::TextEdit::multiline(&mut text).desired_rows(1) } else { egui::TextEdit::singleline(&mut text) };
                let shown = ui.add(field.desired_width(220.0).hint_text(if lines { "Note. Ctrl+Enter to finish" } else { "Text. Enter to finish" }));
                shown.request_focus();
                let (enter, modified, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.modifiers.command || i.modifiers.ctrl, i.key_pressed(egui::Key::Escape)));
                done = escape || (enter && (!lines || modified)) || shown.clicked_elsewhere();
            });
        });
        let words = text.trim_end().to_string();
        match &pick {
            Pick::Note(i) => drop(self.drawing.notes.get_mut(*i).map(|n| n.text = words.clone())),
            Pick::Entity(i) => {
                if let Some(Entity::Text { text: shown, .. }) = self.drawing.draft.get_mut(*i) {
                    *shown = words.clone();
                }
            }
            _ => {}
        }
        self.stale = true;
        if done {
            // Nothing written: nothing kept.
            if words.is_empty() {
                self.selected = Some(pick);
                let had = self.undo.len();
                self.delete_selected();
                self.undo.truncate(had);
            }
        } else {
            self.typing = Some((pick, text));
        }
    }

    // --- the bar ---------------------------------------------------------------------

    /// The Drawing tab: views of parts, what is written on them, and getting the sheet out.
    pub fn ribbon_drawing(&mut self, ui: &mut egui::Ui, files: &[String]) -> bool {
        let before = (self.undo.len(), self.drawing.clone());
        // Put a part on the sheet: choose it, and its front view follows the pointer until a click.
        let name = |f: &str| f.trim_end_matches(".json").trim_end_matches(".sprocky").trim_end_matches(".assembly").to_string();
        let adding = self.tool == Tool::Place && self.placing.as_ref().is_some_and(|p| p.parent.is_none());
        let add = bar_button(ui, icon::PLUS_SQUARE, Some("Add part"), adding, true, None).on_hover_text("Put a part or assembly of the project on the sheet. You can also drag one in from the project list.");
        egui::Popup::menu(&add).show(|ui| {
            ui.set_min_width(190.0);
            for file in files {
                let glyph = if file.ends_with(".assembly.json") { icon::STACK } else { icon::CUBE };
                if ui.button(format!("{glyph}  {}", name(file))).clicked() {
                    self.begin_placing(file);
                    ui.close();
                }
            }
            if files.is_empty() {
                ui.label(RichText::new("Save a part into the project first.").color(theme::faint()));
            }
        });
        let have = !self.of.is_empty() || !self.drawing.views.is_empty();
        if self.of.is_empty() {
            self.of = self.drawing.views.first().map(|v| v.source.clone()).unwrap_or_default();
        }
        let projecting = self.tool == Tool::Place && self.placing.as_ref().is_some_and(|p| p.parent.is_some());
        if bar_button(ui, icon::ARROWS_OUT_CARDINAL, Some("Projected"), projecting, !self.drawing.views.is_empty(), None).on_hover_text("More views of the selected view's part, lined up with it: move away from it across, up or on a diagonal and click").clicked() {
            self.begin_projecting();
        }
        if bar_button(ui, icon::SQUARES_FOUR, Some("Standard"), false, have, None).on_hover_text(format!("Front, top, right and isometric views{}, laid out at a scale that fits the sheet", if self.of.is_empty() { String::new() } else { format!(" of {}", name(&self.of)) })).clicked() {
            if let Some(Pick::View(id)) = &self.selected {
                self.of = self.view(id).map(|v| v.source.clone()).unwrap_or(self.of.clone());
            }
            self.standard_views();
        }
        if bar_button(ui, icon::SQUARE_HALF, Some("Section"), false, have, None).on_hover_text("Add a view cut through the middle of the part. Choose which way it looks, and how deep it cuts, on the left.").clicked() {
            if let Some(Pick::View(id)) = &self.selected {
                self.of = self.view(id).map(|v| v.source.clone()).unwrap_or(self.of.clone());
            }
            self.add_view(Look::Right, true);
        }
        self.tool_buttons(ui, &[
            (Tool::Detail, icon::MAGNIFYING_GLASS_PLUS, "Detail", "Show a small area larger: click the spot in a view, how much to take in, then where the detail goes"),
            (Tool::Break, icon::ARROWS_IN_LINE_HORIZONTAL, "Break", "Leave out a stretch of a long part: click in a view where the stretch begins and where it ends"),
            (Tool::Auxiliary, icon::ANGLE, "Auxiliary", "Look square at a slanted face: click its edge in a view, then where the new view goes"),
        ]);
        bar_rule(ui);
        self.tool_buttons(ui, &[
            (Tool::Select, icon::CURSOR, "Select", "Select, move and delete what is on the sheet"),
            (Tool::Dimension, icon::RULER, "Dimension", "Click two corners, or a circle, then where the size goes"),
            (Tool::Angle, icon::ANGLE, "Angle", "Click the corner, a point on each side, then where the arc goes"),
            (Tool::Note, icon::TEXT_T, "Note", "Click where a note goes, and type it"),
            (Tool::Balloon, icon::CHAT_CIRCLE, "Balloon", "On a view of an assembly: click a part, then where its number goes"),
        ]);
        let listed = self.drawing.parts_list.is_some();
        if bar_button(ui, icon::LIST_NUMBERS, Some("Parts list"), listed, true, None).on_hover_text("A table of the assembly's parts, numbered to match the balloons").clicked() {
            self.changed();
            let [width, height] = self.drawing.sheet.size_mm();
            self.drawing.parts_list = if listed { None } else { Some([width - 10.0, height - 10.0]) };
        }
        bar_rule(ui);
        if bar_button(ui, icon::FILE_PDF, Some("PDF"), false, true, None).on_hover_text("Write the sheet as a PDF, true to size").clicked() {
            self.export("pdf");
        }
        if bar_button(ui, icon::FILE, Some("DXF"), false, true, None).on_hover_text("Write the sheet as a DXF file for other CAD programs").clicked() {
            self.export("dxf");
        }
        if bar_button(ui, icon::FILE_SVG, Some("SVG"), false, true, None).on_hover_text("Write the sheet as an SVG picture").clicked() {
            self.export("svg");
        }
        self.undo.len() != before.0 || self.drawing != before.1
    }

    /// The Draft tab: drawing straight onto the sheet.
    pub fn ribbon_draft(&mut self, ui: &mut egui::Ui) -> bool {
        self.tool_buttons(ui, &[
            (Tool::Select, icon::CURSOR, "Select", "Select, move and delete what is on the sheet"),
            (Tool::Line, icon::LINE_SEGMENT, "Line", "Click point after point. Double-click or Esc to stop."),
            (Tool::Rectangle, icon::RECTANGLE, "Rectangle", "Click two opposite corners"),
            (Tool::Circle, icon::CIRCLE, "Circle", "Click the centre, then a point on the circle"),
            (Tool::Arc, icon::ARROW_BEND_UP_RIGHT, "Arc", "Click the centre, where it starts, and where it ends (anticlockwise)"),
            (Tool::Text, icon::TEXT_T, "Text", "Click where the words go, and type them"),
        ]);
        bar_rule(ui);
        self.tool_buttons(ui, &[
            (Tool::Trim, icon::SCISSORS, "Trim", "Cut a piece of a line, circle or arc away, back to where it meets the others"),
            (Tool::Offset, icon::COPY_SIMPLE, "Offset", "A copy of a line, circle or arc a set distance away"),
            (Tool::Mirror, icon::FLIP_HORIZONTAL, "Mirror", "Click two points of a line to mirror about, then each thing to mirror"),
            (Tool::Dimension, icon::RULER, "Dimension", "Click two ends, or a circle, then where the size goes"),
            (Tool::Angle, icon::ANGLE, "Angle", "Click the corner, a point on each side, then where the arc goes"),
        ]);
        if self.tool == Tool::Offset {
            ui.vertical(|ui| {
                ui.add_space(6.0);
                ui.label(RichText::new("Offset by").size(11.5).color(theme::muted()));
                ui.add(egui::DragValue::new(&mut self.offset_by).range(0.1..=1000.0).speed(0.25).suffix(" mm"));
            });
        }
        bar_rule(ui);
        // The line the next thing is drawn with.
        for (pen, glyph, name, tip) in [(Pen::Thick, icon::MINUS, "Outline", "A thick line: outlines"), (Pen::Thin, icon::LINE_VERTICAL, "Thin", "A thin line"), (Pen::Hidden, icon::DOTS_THREE, "Hidden", "A dashed line: what is behind"), (Pen::Centre, icon::DOTS_SIX, "Centre", "Long and short dashes: centre lines")] {
            if bar_button(ui, glyph, Some(name), self.pen == pen, true, None).on_hover_text(tip).clicked() {
                self.pen = pen;
                // Change the line that is selected, too.
                if let Some(Pick::Entity(i)) = self.selected {
                    self.changed();
                    if let Some(Entity::Line { pen: p, .. } | Entity::Circle { pen: p, .. } | Entity::Arc { pen: p, .. }) = self.drawing.draft.get_mut(i) {
                        *p = pen;
                    }
                    return true;
                }
            }
        }
        false
    }

    fn tool_buttons(&mut self, ui: &mut egui::Ui, tools: &[(Tool, &str, &str, &str)]) {
        for (tool, glyph, name, tip) in tools {
            if bar_button(ui, glyph, Some(name), self.tool == *tool, true, None).on_hover_text(*tip).clicked() {
                self.tool = *tool;
                self.clicks.clear();
            }
        }
    }

    /// Ask where, and write the sheet out.
    fn export(&mut self, kind: &str) {
        let name = if self.drawing.title.title.is_empty() { "drawing".to_string() } else { self.drawing.title.title.clone() };
        let Some(path) = rfd::FileDialog::new().add_filter(kind.to_uppercase(), &[kind]).set_file_name(format!("{name}.{kind}")).set_directory(&self.folder).save_file() else { return };
        let _ = self.write(&path);
    }

    /// Write the sheet to a file: PDF, DXF, SVG or PNG by its ending.
    pub fn write(&mut self, path: &Path) -> Result<(), String> {
        self.refresh();
        let bytes = match path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
            Some("pdf") => self.page.to_pdf(),
            Some("dxf") => self.page.to_dxf().into_bytes(),
            Some("svg") => self.page.to_svg().into_bytes(),
            Some("png") => self.picture(1600),
            _ => return Err("A drawing is written as .pdf, .dxf, .svg or .png.".into()),
        };
        std::fs::write(path, bytes).map_err(|e| e.to_string())
    }

    /// The sheet as a picture, `width` pixels across: for an agent to look at, and for a file.
    pub fn picture(&mut self, width: u32) -> Vec<u8> {
        self.refresh();
        let scale = width as f64 / self.page.width.max(1.0);
        let height = (self.page.height * scale).ceil() as u32;
        let mut image = image::GrayImage::from_pixel(width, height.max(1), image::Luma([255]));
        for (a, b, thick) in self.page.strokes() {
            let (x0, y0, x1, y1) = (a[0] * scale, (self.page.height - a[1]) * scale, b[0] * scale, (self.page.height - b[1]) * scale);
            let half = (thick * scale / 2.0).max(0.6);
            let steps = (((x1 - x0).abs().max((y1 - y0).abs())) * 2.0).ceil().max(1.0) as usize;
            for k in 0..=steps {
                let t = k as f64 / steps as f64;
                let (cx, cy) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
                let reach = half.ceil() as i64;
                for dy in -reach..=reach {
                    for dx in -reach..=reach {
                        let (px, py) = ((cx + dx as f64).round() as i64, (cy + dy as f64).round() as i64);
                        if px >= 0 && py >= 0 && (px as u32) < width && (py as u32) < height && ((px as f64 - cx).powi(2) + (py as f64 - cy).powi(2)).sqrt() <= half + 0.3 {
                            image.put_pixel(px as u32, py as u32, image::Luma([20]));
                        }
                    }
                }
            }
        }
        let mut out = std::io::Cursor::new(vec![]);
        let _ = image::DynamicImage::ImageLuma8(image).write_to(&mut out, image::ImageFormat::Png);
        out.into_inner()
    }

    // --- the panel on the left -------------------------------------------------------

    /// The sheet, the title block and the list of views. Returns whether the drawing changed.
    pub fn panel(&mut self, ui: &mut egui::Ui) -> bool {
        self.refresh();
        let before = self.drawing.clone();
        let mut edit = self.drawing.clone();
        let heading = |ui: &mut egui::Ui, text: &str| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new(text).size(12.0).color(theme::muted()));
            });
        };
        let row = |ui: &mut egui::Ui, label: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.add_sized([62.0, 18.0], egui::Label::new(RichText::new(label).size(12.0).color(theme::muted())).halign(Align::Min));
                add(ui);
            });
        };
        heading(ui, "Sheet");
        row(ui, "Size", &mut |ui| {
            egui::ComboBox::from_id_salt("sheet size").width(70.0).selected_text(edit.sheet.size.clone()).show_ui(ui, |ui| {
                for size in ["A4", "A3", "A2", "A1", "A0", "Letter"] {
                    ui.selectable_value(&mut edit.sheet.size, size.to_string(), size);
                }
            });
            ui.checkbox(&mut edit.sheet.portrait, "Upright");
        });
        row(ui, "Views laid", &mut |ui| {
            egui::ComboBox::from_id_salt("projection").width(120.0).selected_text(if self.first_angle { "First angle" } else { "Third angle" }).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.first_angle, true, "First angle").on_hover_text("ISO, ABNT, DIN: the top view goes below the front view");
                ui.selectable_value(&mut self.first_angle, false, "Third angle").on_hover_text("ANSI: the top view goes above the front view");
            });
        });
        heading(ui, "Title block");
        for (label, field) in [("Title", &mut edit.title.title), ("Number", &mut edit.title.number), ("Drawn by", &mut edit.title.drawn_by), ("Date", &mut edit.title.date), ("Material", &mut edit.title.material)] {
            row(ui, label, &mut |ui| drop(ui.add(egui::TextEdit::singleline(field).desired_width(f32::INFINITY))));
        }
        heading(ui, "Views");
        if edit.views.is_empty() {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 0)).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new("None yet. Drag a part in from the project list, or use Add part in the bar above. To draw on the sheet yourself, use the Draft tab.").size(12.0).color(theme::faint())).wrap());
            });
        }
        let mut select = None;
        for view in &mut edit.views {
            let here = self.selected == Some(Pick::View(view.id.clone()));
            let label = RichText::new(format!("{}  {}", if view.cut.is_some() { icon::SQUARE_HALF } else { icon::FRAME_CORNERS }, view.id)).color(if here { theme::text() } else { theme::muted() });
            if ui.add(egui::Button::new(label).fill(if here { theme::accent_wash() } else { Color32::TRANSPARENT }).frame(here).min_size(egui::vec2(ui.available_width(), theme::ROW)).right_text("")).clicked() {
                select = Some(view.id.clone());
            }
            if !here {
                continue;
            }
            // What the selected view is set to.
            row(ui, "Looks from", &mut |ui| {
                egui::ComboBox::from_id_salt(("look", &view.id)).width(110.0).selected_text(view.look.name()).show_ui(ui, |ui| {
                    for look in Look::ALL {
                        ui.selectable_value(&mut view.look, look, look.name());
                    }
                });
            });
            row(ui, "Scale", &mut |ui| {
                egui::ComboBox::from_id_salt(("scale", &view.id)).width(70.0).selected_text(drawing::scale_text(view.scale)).show_ui(ui, |ui| {
                    for scale in [10.0, 5.0, 2.0, 1.0, 0.5, 0.2, 0.1, 0.05, 0.02] {
                        ui.selectable_value(&mut view.scale, scale, drawing::scale_text(scale));
                    }
                });
            });
            row(ui, "Hidden", &mut |ui| drop(ui.checkbox(&mut view.hidden, "edges dashed")));
            let mut cut = view.cut.is_some();
            row(ui, "Section", &mut |ui| {
                ui.checkbox(&mut cut, "cut at");
                if let Some(depth) = &mut view.cut {
                    ui.add(egui::DragValue::new(depth).speed(0.25).suffix(" mm")).on_hover_text("How far along the way the view looks the cut is made. Everything nearer than this is taken away.");
                }
            });
            if cut != view.cut.is_some() {
                view.cut = cut.then_some(0.0);
            }
            if view.broken.is_some() {
                let mut keep = true;
                row(ui, "Break", &mut |ui| keep = !ui.button("Make whole again").clicked());
                if !keep {
                    view.broken = None;
                }
            }
            if view.source.ends_with(".assembly.json") {
                let mut apart = view.exploded * 100.0;
                row(ui, "Exploded", &mut |ui| drop(ui.add(egui::Slider::new(&mut apart, 0.0..=100.0).suffix("%").fixed_decimals(0).step_by(5.0))));
                view.exploded = apart / 100.0;
            }
        }
        if let Some(id) = select {
            self.selected = Some(Pick::View(id));
            self.tool = Tool::Select;
        }
        // The dimension that is selected: what stands before and after its size.
        if let Some(d) = match self.selected { Some(Pick::Dimension(i)) => edit.dimensions.get_mut(i), _ => None } {
            heading(ui, "Dimension");
            row(ui, "Before", &mut |ui| drop(ui.add(egui::TextEdit::singleline(&mut d.prefix).hint_text("2×").desired_width(70.0)).on_hover_text("Words before the size, such as how many times it applies")));
            row(ui, "Tolerance", &mut |ui| {
                ui.add(egui::DragValue::new(&mut d.plus).range(0.0..=100.0).speed(0.01).prefix("+")).on_hover_text("How much over the size is allowed. The same above and below reads ±.");
                ui.add(egui::DragValue::new(&mut d.minus).range(0.0..=100.0).speed(0.01).prefix("−")).on_hover_text("How much under the size is allowed");
            });
            row(ui, "Fit", &mut |ui| drop(ui.add(egui::TextEdit::singleline(&mut d.fit).hint_text("H7").desired_width(70.0)).on_hover_text("A fit or a few words after the size")));
            if d.view.is_some() {
                let holding = d.hold.iter().filter(|h| h.is_some()).count();
                let points = if d.c.is_some() { 3 } else { 2 };
                egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 2)).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(if holding == points { "Follows the part when it changes." } else { "Measured between free points: it will not follow the part." }).size(11.5).color(theme::faint())).wrap());
                });
            }
        }
        // The drawn thing that is selected, by its numbers.
        if let Some(e) = match self.selected { Some(Pick::Entity(i)) => edit.draft.get_mut(i), _ => None } {
            let number = |ui: &mut egui::Ui, v: &mut f64| drop(ui.add(egui::DragValue::new(v).speed(0.25).max_decimals(2)));
            match e {
                Entity::Line { a, b, .. } => {
                    heading(ui, "Line");
                    row(ui, "From", &mut |ui| {
                        number(ui, &mut a[0]);
                        number(ui, &mut a[1]);
                    });
                    row(ui, "To", &mut |ui| {
                        number(ui, &mut b[0]);
                        number(ui, &mut b[1]);
                    });
                    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                    let (mut long, mut turn) = (dx.hypot(dy), dy.atan2(dx).to_degrees());
                    let was = (long, turn);
                    row(ui, "Length", &mut |ui| drop(ui.add(egui::DragValue::new(&mut long).range(0.01..=10000.0).speed(0.25).max_decimals(2).suffix(" mm"))));
                    row(ui, "Angle", &mut |ui| drop(ui.add(egui::DragValue::new(&mut turn).speed(0.5).max_decimals(2).suffix("°"))));
                    if (long, turn) != was {
                        *b = [a[0] + long * turn.to_radians().cos(), a[1] + long * turn.to_radians().sin()];
                    }
                }
                Entity::Circle { center, radius, .. } => {
                    heading(ui, "Circle");
                    row(ui, "Centre", &mut |ui| {
                        number(ui, &mut center[0]);
                        number(ui, &mut center[1]);
                    });
                    let mut across = *radius * 2.0;
                    row(ui, "Diameter", &mut |ui| drop(ui.add(egui::DragValue::new(&mut across).range(0.01..=10000.0).speed(0.25).max_decimals(2).suffix(" mm"))));
                    *radius = across / 2.0;
                }
                Entity::Arc { center, radius, from, to, .. } => {
                    heading(ui, "Arc");
                    row(ui, "Centre", &mut |ui| {
                        number(ui, &mut center[0]);
                        number(ui, &mut center[1]);
                    });
                    row(ui, "Radius", &mut |ui| drop(ui.add(egui::DragValue::new(radius).range(0.01..=10000.0).speed(0.25).max_decimals(2).suffix(" mm"))));
                    row(ui, "From, to", &mut |ui| {
                        ui.add(egui::DragValue::new(from).speed(0.5).max_decimals(1).suffix("°"));
                        ui.add(egui::DragValue::new(to).speed(0.5).max_decimals(1).suffix("°"));
                    });
                }
                Entity::Text { size, .. } => {
                    heading(ui, "Text");
                    row(ui, "Height", &mut |ui| drop(ui.add(egui::DragValue::new(size).range(1.5..=50.0).speed(0.1).suffix(" mm"))));
                }
            }
        }
        ui.add_space(10.0);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 0)).show(ui, |ui| {
            let count = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
            ui.add(egui::Label::new(RichText::new(format!("{} · {} · {}", count(edit.views.len(), "view"), count(edit.dimensions.len(), "dimension"), count(edit.draft.len(), "drawn line"))).size(12.0).color(theme::faint())).wrap());
        });
        if edit != before {
            // One step back per run of typing, not per letter: note the change when the pointer or keys rest.
            if self.undo.last() != Some(&before) && !ui.ctx().memory(|m| m.focused().is_some()) || self.undo.is_empty() {
                self.undo.push(before);
            }
            self.drawing = edit;
            self.stale = true;
            return true;
        }
        false
    }

    /// What an agent asked for. Returns the drawing as it then stands.
    pub fn agent(&mut self, args: &serde_json::Value) -> Result<serde_json::Value, String> {
        use serde_json::{json, Value};
        let before = self.drawing.clone();
        let mut work = || -> Result<(), String> {
            if let Some(sheet) = args.get("sheet").filter(|s| !s.is_null()) {
                self.drawing.sheet = serde_json::from_value(sheet.clone()).map_err(|e| format!("`sheet` is {{\"size\": \"A3\", \"portrait\": false}} ({e})"))?;
            }
            if let Some(title) = args.get("title").filter(|s| !s.is_null()) {
                self.drawing.title = serde_json::from_value(title.clone()).map_err(|e| format!("`title` holds title, number, drawn_by, date and material ({e})"))?;
            }
            if let Some(of) = args["standard_views_of"].as_str() {
                let file = crate::project::find(&self.folder, of).ok_or_else(|| format!("There is no part or assembly called “{of}” in the project."))?;
                self.of = crate::project::relative(&self.folder, &file);
                self.standard_views();
            }
            for id in args["remove_views"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                if self.view(id).is_none() {
                    return Err(format!("There is no view called “{id}”."));
                }
                self.drawing.views.retain(|v| v.id != id);
                self.drawing.dimensions.retain(|d| d.view.as_deref() != Some(id));
                self.drawing.balloons.retain(|b| b.view != id);
            }
            for view in args["views"].as_array().into_iter().flatten() {
                let mut view = view.clone();
                if let Some(of) = view["of"].as_str() {
                    let file = crate::project::find(&self.folder, of).ok_or_else(|| format!("There is no part or assembly called “{of}” in the project."))?;
                    view["source"] = json!(crate::project::relative(&self.folder, &file));
                }
                let look: Look = serde_json::from_value(view["look"].clone()).unwrap_or_default();
                if view["id"].is_null() {
                    view["id"] = json!(self.fresh_id(look, !view["cut"].is_null()));
                }
                let made: View = serde_json::from_value(view).map_err(|e| format!("A view is not in the right form ({e}). It needs {{\"of\": part name, \"look\": \"front\", \"at\": [x, y], \"scale\": 1}}."))?;
                // The same id changes the view that is there.
                match self.drawing.views.iter_mut().find(|v| v.id == made.id) {
                    Some(old) => *old = made,
                    None => self.drawing.views.push(made),
                }
            }
            for dimension in args["dimensions"].as_array().into_iter().flatten() {
                let made: Dimension = serde_json::from_value(dimension.clone()).map_err(|e| format!("A dimension is not in the right form ({e}). It needs {{\"view\": id, \"a\": [x,y,z], \"b\": [x,y,z], \"kind\": \"horizontal\", \"offset\": 10}}, the points in the part's own coordinates."))?;
                if made.view.as_ref().is_some_and(|id| self.view(id).is_none()) {
                    return Err(format!("A dimension names the view “{}”, which is not on the sheet.", made.view.unwrap_or_default()));
                }
                self.drawing.dimensions.push(made);
            }
            if args["clear_dimensions"].as_bool() == Some(true) {
                let fresh = args["dimensions"].as_array().map_or(0, Vec::len);
                let keep = self.drawing.dimensions.len() - fresh;
                self.drawing.dimensions.drain(..keep);
            }
            for note in args["notes"].as_array().into_iter().flatten() {
                self.drawing.notes.push(serde_json::from_value(note.clone()).map_err(|e| format!("A note is {{\"at\": [x, y], \"text\": \"…\"}} ({e})"))?);
            }
            for entity in args["draw"].as_array().into_iter().flatten() {
                self.drawing.draft.push(serde_json::from_value(entity.clone()).map_err(|e| format!("Something to draw is not in the right form ({e}). Lines are {{\"type\": \"line\", \"a\": [x,y], \"b\": [x,y]}}, circles {{\"type\": \"circle\", \"center\": [x,y], \"radius\": r}}, arcs add \"from\" and \"to\" in degrees, text is {{\"type\": \"text\", \"at\": [x,y], \"text\": \"…\"}}. \"pen\" is thick, thin, hidden or centre."))?);
            }
            if let Some(id) = args["balloon_every_part_of"].as_str() {
                if self.view(id).is_none() {
                    return Err(format!("There is no view called “{id}”."));
                }
                self.stale = true;
                if self.auto_balloons(id) == 0 {
                    return Err(format!("The view “{id}” does not show an assembly, so there are no parts to number."));
                }
            }
            for balloon in args["balloons"].as_array().into_iter().flatten() {
                self.drawing.balloons.push(serde_json::from_value(balloon.clone()).map_err(|e| format!("A balloon is {{\"view\": id, \"part\": index, \"at\": [x, y]}} ({e})"))?);
            }
            match &args["parts_list"] {
                Value::Bool(false) => self.drawing.parts_list = None,
                Value::Bool(true) => {
                    let [width, height] = self.drawing.sheet.size_mm();
                    self.drawing.parts_list = Some([width - 10.0, height - 10.0]);
                }
                Value::Array(_) => self.drawing.parts_list = serde_json::from_value(args["parts_list"].clone()).ok(),
                _ => {}
            }
            Ok(())
        };
        if let Err(why) = work() {
            self.drawing = before;
            self.stale = true;
            return Err(why);
        }
        if self.drawing != before {
            self.undo.push(before);
        }
        self.stale = true;
        self.refresh();
        let mut written = Value::Null;
        if let Some(name) = args["export"].as_str() {
            let file = self.folder.join(name);
            self.write(&file)?;
            written = json!(file.to_string_lossy());
        }
        let [width, height] = self.drawing.sheet.size_mm();
        Ok(json!({
            "sheet_mm": [width, height],
            "note": "Positions on the sheet are in mm from its bottom left. The border is 10 mm in and the title block takes the bottom right 170 × 30 mm. Points of dimensions are in the part's own coordinates.",
            "views": self.drawing.views.iter().map(|v| {
                let covers = self.page.views.iter().find(|p| p.0 == v.id).map(|p| json!({"from": p.1, "to": p.2}));
                let (corners, circles) = self.shown.get(&v.id).map(|(_, s)| (s.projection.corners.iter().map(|c| c.1).collect::<Vec<_>>(), s.projection.circles.iter().map(|c| json!({"centre": c.2, "radius": c.1, "a_point_on_it": c.3})).collect::<Vec<_>>())).unwrap_or_default();
                let parts = self.shown.get(&v.id).map(|(_, s)| s.parts.iter().map(|p| p.0.clone()).collect::<Vec<_>>()).unwrap_or_default();
                json!({"id": v.id, "of": v.source, "look": v.look, "at": v.at, "scale": v.scale, "hidden": v.hidden, "cut": v.cut, "exploded": v.exploded, "covers_on_sheet": covers,
                    "corners_to_measure_between": corners.into_iter().take(60).collect::<Vec<_>>(), "circles": circles, "parts": parts})
            }).collect::<Vec<_>>(),
            "dimensions": self.drawing.dimensions.len(),
            "notes": self.drawing.notes.len(),
            "drawn_by_hand": self.drawing.draft.len(),
            "balloons": self.drawing.balloons.len(),
            "parts_list": self.drawing.parts_list,
            "problems": self.page.problems,
            "written_to": written,
        }))
    }
}

fn gap2(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn segment_distance(p: P2, a: P2, b: P2) -> f64 {
    let (ab, ap) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if len2 < 1e-12 { 0.0 } else { ((ap[0] * ab[0] + ap[1] * ab[1]) / len2).clamp(0.0, 1.0) };
    gap2(p, [a[0] + ab[0] * t, a[1] + ab[1] * t])
}

fn turn_of(centre: P2, p: P2) -> f64 {
    (p[1] - centre[1]).atan2(p[0] - centre[0]).to_degrees()
}

/// Whether a direction (degrees) lies on an arc running anticlockwise from `from` to `to`.
fn on_arc(from: f64, to: f64, turn: f64) -> bool {
    let sweep = (to - from).rem_euclid(360.0);
    let sweep = if sweep < 1e-9 { 360.0 } else { sweep };
    (turn - from).rem_euclid(360.0) <= sweep + 1e-6
}

fn entity_distance(e: &Entity, p: P2) -> f64 {
    match e {
        Entity::Line { a, b, .. } => segment_distance(p, *a, *b),
        Entity::Circle { center, radius, .. } => (gap2(p, *center) - radius).abs(),
        Entity::Arc { center, radius, from, to, .. } => {
            if on_arc(*from, *to, turn_of(*center, p)) {
                (gap2(p, *center) - radius).abs()
            } else {
                let end = |t: f64| [center[0] + radius * t.to_radians().cos(), center[1] + radius * t.to_radians().sin()];
                gap2(p, end(*from)).min(gap2(p, end(*to)))
            }
        }
        Entity::Text { at, text, size } => {
            let inside = p[0] >= at[0] - 1.0 && p[0] <= at[0] + drawing::text_width(text, *size) + 1.0 && p[1] >= at[1] - 1.0 && p[1] <= at[1] + size * 1.2;
            if inside { 0.0 } else { gap2(p, *at) }
        }
    }
}

/// A round thing as its middle, radius and, for an arc, where it runs from and to.
fn round_of(e: &Entity) -> Option<(P2, f64, Option<(f64, f64)>)> {
    match e {
        Entity::Circle { center, radius, .. } => Some((*center, *radius, None)),
        Entity::Arc { center, radius, from, to, .. } => Some((*center, *radius, Some((*from, *to)))),
        _ => None,
    }
}

/// Whether a point known to be on an entity's line or circle is on the entity itself.
fn holds(e: &Entity, p: P2) -> bool {
    match e {
        Entity::Line { a, b, .. } => segment_distance(p, *a, *b) < 1e-6,
        Entity::Arc { center, from, to, .. } => on_arc(*from, *to, turn_of(*center, p)),
        _ => true,
    }
}

/// Where two drawn things meet.
fn meetings(one: &Entity, other: &Entity) -> Vec<P2> {
    let found: Vec<P2> = match (one, other) {
        (Entity::Line { a, b, .. }, Entity::Line { a: c, b: d, .. }) => {
            let (r, s) = ([b[0] - a[0], b[1] - a[1]], [d[0] - c[0], d[1] - c[1]]);
            let cross = r[0] * s[1] - r[1] * s[0];
            if cross.abs() < 1e-12 {
                vec![]
            } else {
                let t = ((c[0] - a[0]) * s[1] - (c[1] - a[1]) * s[0]) / cross;
                vec![[a[0] + r[0] * t, a[1] + r[1] * t]]
            }
        }
        (Entity::Line { a, b, .. }, round) | (round, Entity::Line { a, b, .. }) => match round_of(round) {
            None => vec![],
            Some((centre, radius, _)) => {
                let (d, f) = ([b[0] - a[0], b[1] - a[1]], [a[0] - centre[0], a[1] - centre[1]]);
                let (qa, qb, qc) = (d[0] * d[0] + d[1] * d[1], 2.0 * (f[0] * d[0] + f[1] * d[1]), f[0] * f[0] + f[1] * f[1] - radius * radius);
                let disc = qb * qb - 4.0 * qa * qc;
                if qa < 1e-18 || disc < 0.0 {
                    vec![]
                } else {
                    [-1.0, 1.0].iter().map(|sign| (-qb + sign * disc.sqrt()) / (2.0 * qa)).map(|t| [a[0] + d[0] * t, a[1] + d[1] * t]).collect()
                }
            }
        },
        (one, other) => match (round_of(one), round_of(other)) {
            (Some((c0, r0, _)), Some((c1, r1, _))) => {
                let apart = gap2(c0, c1);
                if apart < 1e-9 || apart > r0 + r1 || apart < (r0 - r1).abs() {
                    vec![]
                } else {
                    let along = (r0 * r0 - r1 * r1 + apart * apart) / (2.0 * apart);
                    let off = (r0 * r0 - along * along).max(0.0).sqrt();
                    let way = [(c1[0] - c0[0]) / apart, (c1[1] - c0[1]) / apart];
                    let foot = [c0[0] + way[0] * along, c0[1] + way[1] * along];
                    vec![[foot[0] - way[1] * off, foot[1] + way[0] * off], [foot[0] + way[1] * off, foot[1] - way[0] * off]]
                }
            }
            _ => vec![],
        },
    };
    found.into_iter().filter(|p| holds(one, *p) && holds(other, *p)).collect()
}

/// What is left of a drawn thing when the piece under `at` is cut away, back to where it meets the others.
/// Nothing is left of a thing that meets nothing.
fn trim_entity(e: &Entity, at: P2, others: &[&Entity]) -> Vec<Entity> {
    let cuts: Vec<P2> = others.iter().flat_map(|o| meetings(e, o)).collect();
    match e {
        Entity::Line { a, b, pen } => {
            let d = [b[0] - a[0], b[1] - a[1]];
            let len2 = (d[0] * d[0] + d[1] * d[1]).max(1e-18);
            let along = |p: P2| ((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len2;
            let point = |t: f64| [a[0] + d[0] * t, a[1] + d[1] * t];
            let here = along(at).clamp(0.0, 1.0);
            let low = cuts.iter().map(|p| along(*p)).filter(|t| *t < here && *t > 1e-9).fold(0.0, f64::max);
            let high = cuts.iter().map(|p| along(*p)).filter(|t| *t > here && *t < 1.0 - 1e-9).fold(1.0, f64::min);
            let mut left = vec![];
            if low > 0.0 {
                left.push(Entity::Line { a: *a, b: point(low), pen: *pen });
            }
            if high < 1.0 {
                left.push(Entity::Line { a: point(high), b: *b, pen: *pen });
            }
            left
        }
        Entity::Circle { center, radius, pen } => {
            let here = turn_of(*center, at);
            // How far round from the click each meeting is, anticlockwise.
            let mut round: Vec<f64> = cuts.iter().map(|p| (turn_of(*center, *p) - here).rem_euclid(360.0)).collect();
            round.sort_by(f64::total_cmp);
            round.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
            match (round.first(), round.last()) {
                (Some(next), Some(before)) if round.len() >= 2 => vec![Entity::Arc { center: *center, radius: *radius, from: here + next, to: here + before, pen: *pen }],
                _ => vec![],
            }
        }
        Entity::Arc { center, radius, from, to, pen } => {
            let sweep = (to - from).rem_euclid(360.0);
            let sweep = if sweep < 1e-9 { 360.0 } else { sweep };
            let along = |p: P2| (turn_of(*center, p) - from).rem_euclid(360.0);
            let here = along(at).min(sweep);
            let low = cuts.iter().map(|p| along(*p)).filter(|t| *t < here && *t > 1e-6).fold(0.0, f64::max);
            let high = cuts.iter().map(|p| along(*p)).filter(|t| *t > here && *t < sweep - 1e-6).fold(sweep, f64::min);
            let mut left = vec![];
            if low > 0.0 {
                left.push(Entity::Arc { center: *center, radius: *radius, from: *from, to: from + low, pen: *pen });
            }
            if high < sweep {
                left.push(Entity::Arc { center: *center, radius: *radius, from: from + high, to: *to, pen: *pen });
            }
            left
        }
        Entity::Text { .. } => vec![e.clone()],
    }
}

/// A copy of a line, circle or arc `by` mm away, on the side of `toward`.
fn offset_entity(e: &Entity, toward: P2, by: f64) -> Option<Entity> {
    match e {
        Entity::Line { a, b, pen } => {
            let long = gap2(*a, *b);
            if long < 1e-9 {
                return None;
            }
            let mut out = [-(b[1] - a[1]) / long, (b[0] - a[0]) / long];
            if (toward[0] - a[0]) * out[0] + (toward[1] - a[1]) * out[1] < 0.0 {
                out = [-out[0], -out[1]];
            }
            Some(Entity::Line { a: [a[0] + out[0] * by, a[1] + out[1] * by], b: [b[0] + out[0] * by, b[1] + out[1] * by], pen: *pen })
        }
        Entity::Circle { center, radius, pen } => {
            let r = if gap2(toward, *center) > *radius { radius + by } else { radius - by };
            (r > 1e-6).then_some(Entity::Circle { center: *center, radius: r, pen: *pen })
        }
        Entity::Arc { center, radius, from, to, pen } => {
            let r = if gap2(toward, *center) > *radius { radius + by } else { radius - by };
            (r > 1e-6).then_some(Entity::Arc { center: *center, radius: r, from: *from, to: *to, pen: *pen })
        }
        Entity::Text { .. } => None,
    }
}

/// A drawn thing mirrored about the line through two points.
fn mirror_entity(e: &Entity, p: P2, q: P2) -> Entity {
    let long = gap2(p, q).max(1e-12);
    let way = [(q[0] - p[0]) / long, (q[1] - p[1]) / long];
    let flip = |v: P2| {
        let along = (v[0] - p[0]) * way[0] + (v[1] - p[1]) * way[1];
        let foot = [p[0] + way[0] * along, p[1] + way[1] * along];
        [2.0 * foot[0] - v[0], 2.0 * foot[1] - v[1]]
    };
    let axis = way[1].atan2(way[0]).to_degrees();
    match e {
        Entity::Line { a, b, pen } => Entity::Line { a: flip(*a), b: flip(*b), pen: *pen },
        Entity::Circle { center, radius, pen } => Entity::Circle { center: flip(*center), radius: *radius, pen: *pen },
        // Mirrored, an arc runs the other way round: its ends change places.
        Entity::Arc { center, radius, from, to, pen } => Entity::Arc { center: flip(*center), radius: *radius, from: (2.0 * axis - to).rem_euclid(360.0), to: (2.0 * axis - from).rem_euclid(360.0), pen: *pen },
        Entity::Text { at, text, size } => Entity::Text { at: flip(*at), text: text.clone(), size: *size },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn part_file(dir: &Path, name: &str, commands: &[&str]) {
        let mut engine = Engine::new(OcctKernel);
        for command in commands {
            assert!(engine.apply(serde_json::from_str(command).unwrap()).ok, "{command}");
        }
        assert!(engine.apply(Command::Save { path: dir.join(name).to_string_lossy().into_owned() }).ok);
    }

    #[test]
    fn a_part_becomes_a_dimensioned_drawing_and_is_written_out() {
        let dir = std::env::temp_dir().join(format!("sprocky-drawing-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        part_file(&dir, "plate.sprocky.json", &[
            r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[0,0],"max":[60,40]},"holes":[{"type":"circle","center":[20,15],"radius":5}]}]}}"#,
            r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":10},"op":"add"}}"#,
        ]);
        // The usual four views, at the largest usual scale that fits an A3 sheet.
        let mut doc = DrawingDoc::of_file(dir.clone(), "plate.sprocky.json", "Plate");
        assert_eq!(doc.drawing.views.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["front", "top", "right", "isometric"]);
        assert!(doc.drawing.views.iter().all(|v| v.scale == 2.0), "{:?}", doc.drawing.views[0].scale);
        let page = doc.page().clone();
        assert!(page.problems.is_empty(), "{:?}", page.problems);
        // First angle: the top view is below the front, the right view to its left. Nothing overlaps or leaves the sheet.
        let covers = |id: &str| page.views.iter().find(|v| v.0 == id).map(|v| (v.1, v.2)).unwrap();
        let (front, top, right, iso) = (covers("front"), covers("top"), covers("right"), covers("isometric"));
        assert!(top.1[1] < front.0[1] && right.1[0] < front.0[0] && iso.0[0] > front.1[0]);
        for (low, high) in [front, top, right, iso] {
            assert!(low[0] > 10.0 && low[1] > 40.0 && high[0] < 410.0 && high[1] < 287.0, "{low:?} {high:?}");
        }
        assert_eq!((front.1[0] - front.0[0], front.1[1] - front.0[1]), (120.0, 80.0));
        // The hole shows as a circle in the front view, with its centre to measure from, and as hidden lines from above.
        let (_, front_shown) = &doc.shown["front"];
        assert_eq!(front_shown.projection.circles.len(), 1);
        assert!((front_shown.projection.circles[0].1 - 5.0).abs() < 1e-3);
        assert!(!doc.shown["top"].1.projection.hidden.is_empty() && doc.shown["isometric"].1.projection.hidden.is_empty());

        // Pointing at things: the corner nearest a place on the sheet, and the circle.
        let corner = doc.snap([front.0[0] + 0.8, front.0[1] - 0.6], 3.0).expect("the bottom left corner of the front view");
        assert!(corner.view.as_deref() == Some("front") && corner.model[0].abs() < 1e-6 && corner.model[1].abs() < 1e-6);
        let hole = doc.snap([front.0[0] + 40.0 + 10.0, front.0[1] + 30.0], 3.0).expect("on the rim of the hole");
        assert!(hole.circle.is_some());
        // Where the pointer is beside two points says which way the dimension runs.
        assert_eq!(DrawingDoc::placed([0.0, 0.0], [60.0, 40.0], [30.0, -9.0]).0, DimKind::Horizontal);
        assert_eq!(DrawingDoc::placed([0.0, 0.0], [60.0, 40.0], [70.0, 20.0]), (DimKind::Vertical, 10.0));
        assert_eq!(DrawingDoc::placed([0.0, 0.0], [60.0, 40.0], [-20.0, 50.0]).0, DimKind::Aligned);

        // An agent dimensions it, adds a section and a note, draws a centre line, and asks for the files.
        let done = doc
            .agent(&json!({
                "title": {"title": "Plate", "drawn_by": "Assistant", "material": "PLA"},
                "dimensions": [
                    {"view": "front", "a": [0, 0, 10], "b": [60, 0, 10], "kind": "horizontal", "offset": -10},
                    {"view": "front", "a": [60, 0, 10], "b": [60, 40, 10], "kind": "vertical", "offset": 10},
                    {"view": "front", "a": [20, 15, 10], "b": [25, 15, 10], "kind": "diameter", "offset": 8}],
                "views": [{"of": "plate", "look": "right", "at": [330, 90], "scale": 2, "cut": 20}],
                "notes": [{"at": [20, 280], "text": "All dimensions in mm"}],
                "draw": [{"type": "line", "a": [20, 60], "b": [60, 60], "pen": "centre"}],
                "export": "plate.pdf"}))
            .unwrap();
        assert_eq!((done["dimensions"].as_u64(), done["views"].as_array().map(Vec::len), done["problems"].as_array().map(Vec::len)), (Some(3), Some(5), Some(0)), "{done}");
        assert_eq!(done["views"][4]["id"], "section");
        assert!(done["views"][0]["corners_to_measure_between"].as_array().unwrap().len() >= 4 && done["views"][0]["circles"][0]["radius"].as_f64().is_some());
        let page = doc.page().clone();
        let texts: Vec<&str> = page.marks.iter().filter_map(|m| if let Mark::Text { text, .. } = m { Some(text.as_str()) } else { None }).collect();
        for expected in ["60", "40", "Ø10", "Plate", "PLA", "2:1", "All dimensions in mm", "Section, right"] {
            assert!(texts.contains(&expected), "{expected} in {texts:?}");
        }
        // The section through x = 20 passes through the hole: two hatched pieces of plate either side of it.
        let section = &doc.shown["section"].1.projection;
        assert!(!section.hatch.is_empty() && section.cut.len() >= 8, "{}", section.cut.len());
        let pdf = std::fs::read(dir.join("plate.pdf")).unwrap();
        assert!(pdf.starts_with(b"%PDF-1.4") && pdf.len() > 5000);
        for kind in ["dxf", "svg", "png"] {
            doc.write(&dir.join(format!("plate.{kind}"))).unwrap();
        }
        assert!(std::fs::read_to_string(dir.join("plate.dxf")).unwrap().contains("0\nLINE\n8\nHIDDEN\n"));
        assert!(std::fs::read(dir.join("plate.png")).unwrap().starts_with(&[0x89, b'P', b'N', b'G']));
        // A mistake changes nothing.
        let views = doc.drawing.views.len();
        assert!(doc.agent(&json!({"views": [{"of": "bolt", "look": "front", "at": [10, 10]}]})).unwrap_err().contains("bolt"));
        assert!(doc.agent(&json!({"dimensions": [{"view": "back", "a": [0, 0, 0], "b": [1, 0, 0]}]})).unwrap_err().contains("back"));
        assert_eq!(doc.drawing.views.len(), views);

        // Saved and opened again it is the same drawing; when the part changes, the views follow.
        let file = dir.join("plate.drawing.json");
        doc.save(&file).unwrap();
        let mut again = DrawingDoc::open(&file).unwrap();
        assert_eq!(again.drawing, doc.drawing);
        part_file(&dir, "plate.sprocky.json", &[
            r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[0,0],"max":[80,40]}}]}}"#,
            r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":10},"op":"add"}}"#,
        ]);
        again.page();
        again.file_changed(&dir.join("plate.sprocky.json"));
        let wide = again.page().views[0].clone();
        assert_eq!(wide.2[0] - wide.1[0], 160.0, "the front view is now 80 mm at 2:1");
        // Deleting a view takes its dimensions with it, and one undo brings both back.
        again.selected = Some(Pick::View("front".into()));
        assert!(again.delete_selected() && again.drawing.dimensions.is_empty() && again.drawing.views.len() == 4);
        assert!(again.undo() && again.drawing.dimensions.len() == 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn overall_sizes_a_detail_and_balloons_come_out_right() {
        let dir = std::env::temp_dir().join(format!("sprocky-drawing-detail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // A round bar on its side: its outline has no corners at the top and bottom, only its ends.
        part_file(&dir, "bar.sprocky.json", &[
            r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"yz","profiles":[{"outer":{"type":"circle","center":[0,0],"radius":10},"holes":[{"type":"circle","center":[0,0],"radius":3}]}]}}"#,
            r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":50},"op":"add"}}"#,
        ]);
        let mut doc = DrawingDoc::of_file(dir.clone(), "bar.sprocky.json", "Bar");
        doc.overall_dimensions("front");
        let page = doc.page().clone();
        let texts: Vec<&str> = page.marks.iter().filter_map(|m| if let Mark::Text { text, .. } = m { Some(text.as_str()) } else { None }).collect();
        assert!(texts.contains(&"50") && texts.contains(&"20"), "length and diameter in {texts:?}");
        // A detail of the bore, seen from the end, four times the size of that view.
        let scale = doc.drawing.views[0].scale;
        let state = doc.agent(&json!({"views": [{"id": "bore", "of": "bar", "look": "right", "at": [330, 90], "scale": scale * 4.0, "detail": {"at": [0, 0, 0], "radius": 5}}]})).unwrap();
        assert!(state["problems"].as_array().unwrap().is_empty(), "{state}");
        let page = doc.page().clone();
        let bore = page.views.iter().find(|v| v.0 == "bore").unwrap();
        assert!((bore.2[0] - bore.1[0] - 10.0 * scale * 4.0).abs() < 1e-9, "the detail is its circle wide");
        assert!(page.marks.iter().any(|m| matches!(m, Mark::Text { text, .. } if text.starts_with("Detail A"))));
        // Numbering parts needs an assembly, and says so; the drawing is left as it was.
        let before = doc.drawing.clone();
        assert!(doc.agent(&json!({"balloon_every_part_of": "front"})).unwrap_err().contains("assembly"));
        assert_eq!(doc.drawing, before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn round_parts_show_both_sides_of_every_cylinder() {
        let dir = std::env::temp_dir().join(format!("sprocky-drawing-round-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // A plate with full round ends and a hole, and a round boss standing on it.
        part_file(&dir, "link.sprocky.json", &[
            r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"path","start":[0,0],"segments":[{"type":"line","to":[40,0]},{"type":"arc","via":[55,15],"to":[40,30]},{"type":"line","to":[0,30]},{"type":"arc","via":[-15,15],"to":[0,0]}]},"holes":[{"type":"circle","center":[0,15],"radius":6}]}]}}"#,
            r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":12}}}"#,
            r#"{"cmd":"add","feature":{"id":"s2","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"circle","center":[40,15],"radius":9}}]}}"#,
            r#"{"cmd":"add","feature":{"id":"e2","type":"extrude","sketch":"s2","extent":{"type":"blind","distance":30}}}"#,
        ]);
        let mesh = part_mesh(&dir.join("link.sprocky.json")).unwrap();
        // From above, every cylinder is two upright lines: the boss at x = 31 and 49, seen; the hole at ±6, hidden;
        // the round ends at -15 and 55.
        let top = drawing::project(&mesh, Look::Top, true, None);
        let upright_at = |lines: &[[P2; 2]], x: f64| lines.iter().filter(|l| (l[0][0] - x).abs() < 0.05 && (l[1][0] - x).abs() < 0.05).map(|l| (l[0][1] - l[1][1]).abs()).sum::<f64>();
        for x in [31.0, 49.0] {
            assert!((upright_at(&top.visible, x) - 18.0).abs() < 0.5, "the boss's side at x = {x}: {}", upright_at(&top.visible, x));
        }
        for x in [-15.0, 55.0] {
            assert!((upright_at(&top.visible, x) - 12.0).abs() < 0.5, "the plate's end at x = {x}: {}", upright_at(&top.visible, x));
        }
        for x in [-6.0, 6.0] {
            assert!((upright_at(&top.hidden, x) - 12.0).abs() < 0.5, "the hole's side at x = {x}: {}", upright_at(&top.hidden, x));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dimensions_follow_the_part_when_it_changes() {
        let dir = std::env::temp_dir().join(format!("sprocky-drawing-follow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let plate = |width: f64, hole_x: f64, hole_r: f64| {
            part_file(&dir, "plate.sprocky.json", &[
                &format!(r#"{{"cmd":"add","feature":{{"id":"s","type":"sketch","plane":"xy","profiles":[{{"outer":{{"type":"rect","min":[0,0],"max":[{width},40]}},"holes":[{{"type":"circle","center":[{hole_x},20],"radius":{hole_r}}}]}}]}}}}"#),
                r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":10}}}"#,
            ]);
        };
        plate(60.0, 20.0, 5.0);
        let mut doc = DrawingDoc::new(dir.clone());
        doc.agent(&json!({"views": [{"id": "front", "of": "plate", "look": "front", "at": [150, 150], "scale": 1}], "dimensions": [
            {"view": "front", "a": [0, 0, 10], "b": [60, 0, 10], "kind": "horizontal", "offset": -10},
            {"view": "front", "a": [0, 0, 10], "b": [20, 20, 10], "kind": "horizontal", "offset": -20},
            {"view": "front", "a": [20, 20, 10], "b": [25, 20, 10], "kind": "diameter", "offset": 8},
            {"view": "front", "a": [0, 0, 10], "b": [60, 0, 10], "c": [0, 40, 10], "kind": "angle", "offset": 15}]})).unwrap();
        let texts = |doc: &mut DrawingDoc| -> Vec<String> { doc.page().marks.iter().filter_map(|m| if let Mark::Text { text, .. } = m { Some(text.clone()) } else { None }).collect() };
        let before = texts(&mut doc);
        for wanted in ["60", "20", "Ø10", "90°"] {
            assert!(before.iter().any(|t| t == wanted), "{wanted} in {before:?}");
        }
        assert!(doc.drawing.dimensions.iter().all(|d| d.hold[0].is_some()), "each dimension took hold of the part: {:?}", doc.drawing.dimensions);
        // The plate grows, the hole moves and gets bigger: every size follows, and nothing is lost.
        plate(85.0, 32.0, 7.5);
        doc.file_changed(&dir.join("plate.sprocky.json"));
        let after = texts(&mut doc);
        for wanted in ["85", "32", "Ø15", "90°"] {
            assert!(after.iter().any(|t| t == wanted), "{wanted} in {after:?}");
        }
        assert!(doc.page().problems.is_empty(), "{:?}", doc.page().problems);
        // The hole is taken out: its two dimensions say that they have lost it, and stay where they were.
        part_file(&dir, "plate.sprocky.json", &[
            r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[0,0],"max":[85,40]}}]}}"#,
            r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":10}}}"#,
        ]);
        doc.file_changed(&dir.join("plate.sprocky.json"));
        assert!(doc.page().problems.iter().any(|p| p.contains("no longer")), "{:?}", doc.page().problems);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn drawn_lines_trim_offset_and_mirror() {
        let line = |a: P2, b: P2| Entity::Line { a, b, pen: Pen::Thick };
        let (level, upright, circle) = (line([0.0, 0.0], [100.0, 0.0]), line([40.0, -20.0], [40.0, 20.0]), Entity::Circle { center: [70.0, 0.0], radius: 10.0, pen: Pen::Thick });
        // The level line is cut where the upright one and the circle cross it: clicking between them leaves the two ends.
        assert_eq!(trim_entity(&level, [50.0, 0.5], &[&upright, &circle]), vec![line([0.0, 0.0], [40.0, 0.0]), line([60.0, 0.0], [100.0, 0.0])]);
        // Clicking past the last crossing takes only that end.
        assert_eq!(trim_entity(&level, [95.0, 0.0], &[&upright, &circle]), vec![line([0.0, 0.0], [80.0, 0.0])]);
        // A circle crossed twice loses the side that was clicked and becomes an arc on the other.
        let left = trim_entity(&circle, [70.0, 10.0], &[&level]);
        assert!(matches!(left.as_slice(), [Entity::Arc { from, to, .. }] if (from.rem_euclid(360.0) - 180.0).abs() < 1e-6 && to.rem_euclid(360.0).abs() < 1e-6), "{left:?}");
        // A line that meets nothing goes altogether.
        assert!(trim_entity(&upright, [40.0, 5.0], &[&circle]).is_empty());
        // Offset: to the side of the pointer, by the distance.
        assert_eq!(offset_entity(&level, [50.0, 3.0], 5.0), Some(line([0.0, 5.0], [100.0, 5.0])));
        assert_eq!(offset_entity(&circle, [70.0, 1.0], 4.0), Some(Entity::Circle { center: [70.0, 0.0], radius: 6.0, pen: Pen::Thick }));
        assert_eq!(offset_entity(&circle, [70.0, 1.0], 12.0), None);
        // Mirror about the upright line x = 40.
        assert_eq!(mirror_entity(&circle, [40.0, -20.0], [40.0, 20.0]), Entity::Circle { center: [10.0, 0.0], radius: 10.0, pen: Pen::Thick });
        let arc = Entity::Arc { center: [50.0, 0.0], radius: 5.0, from: 0.0, to: 90.0, pen: Pen::Thin };
        let Entity::Arc { center, from, to, .. } = mirror_entity(&arc, [40.0, -20.0], [40.0, 20.0]) else { panic!() };
        assert!((center[0] - 30.0).abs() < 1e-9 && (from - 90.0).abs() < 1e-9 && (to - 180.0).abs() < 1e-9, "{center:?} {from} {to}");
    }

    #[test]
    fn a_view_is_placed_and_others_projected_from_it() {
        let dir = std::env::temp_dir().join(format!("sprocky-drawing-place-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        part_file(&dir, "block.sprocky.json", &[
            r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"rect","min":[0,0],"max":[60,40]}}]}}"#,
            r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":10}}}"#,
        ]);
        let mut doc = DrawingDoc::new(dir.clone());
        doc.begin_placing("block.sprocky.json");
        // The first view is the front, at a scale that leaves room round it.
        let (look, at, size, scale) = doc.placement([200.0, 160.0]).unwrap();
        assert_eq!((look, at, size, scale), (Look::Front, [200.0, 160.0], [120.0, 80.0], 2.0));
        doc.drawing.views.push(View { id: "front".into(), source: "block.sprocky.json".into(), look, at, scale, hidden: true, cut: None, exploded: 0.0, detail: None, broken: None });
        doc.placing = Some(Placing { source: "block.sprocky.json".into(), parent: Some("front".into()) });
        // In first angle, below the front is the top view, straight under it; to the right is the left side.
        let (look, at, size, _) = doc.placement([230.0, 60.0]).unwrap();
        assert_eq!((look, at, size), (Look::Top, [200.0, 60.0], [120.0, 20.0]));
        assert_eq!(doc.placement([330.0, 170.0]).map(|p| (p.0, p.1)), Some((Look::Left, [330.0, 160.0])));
        // Out on a diagonal it is the isometric, wherever the pointer is.
        assert_eq!(doc.placement([320.0, 250.0]).map(|p| (p.0, p.1)), Some((Look::Iso, [320.0, 250.0])));
        // A view dragged nearly level with another falls into line with it.
        doc.zoom = 2.0;
        assert_eq!(doc.aligned(None, [330.0, 161.5]).0, [330.0, 160.0]);
        assert_eq!(doc.aligned(None, [330.0, 190.0]).0, [330.0, 190.0]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
