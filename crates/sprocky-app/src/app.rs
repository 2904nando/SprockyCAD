//! The application window: layout, commands, and how the pieces talk to the model.
//!
//! Layout (see docs/DESIGN.md):
//!   top bar      tools for the current mode, undo/redo, command search
//!   left panel   the feature tree (the model's history)
//!   centre       the 3D view, with the mode banner and view controls floating on it
//!   right panel  the inspector, only while something is being edited
//!   status bar   what the current tool expects next, and facts about the body

use crate::chat::Chat;
use crate::faces::{EdgeMap, FaceMap, CURVED};
use crate::sketch_ui::{curve_outline, PatternKind, Relation, SketchSession, Tool};
use std::f32::consts::FRAC_PI_2;
use crate::theme;
use crate::viewport::{Display, iso_rotation, Camera, SceneRenderer};
use eframe::egui::{self, Align, Align2, Color32, FontId, Key, KeyboardShortcut, Layout, Modifiers, Pos2, Rect, RichText, Sense, Stroke};
use egui_phosphor::regular as icon;
use glam::{Mat3, Quat, Vec3};
use sprocky_core::{Command, Engine, ExportFormat, Extent, Feature, FeatureKind, Loop, Op, Plane, Segment, SketchGeometry, SprockyError};
use sprocky_occt::OcctKernel;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    New,
    Open,
    Save,
    SaveAs,
    /// Make a folder for a new design and work in it.
    NewProject,
    /// Start an assembly in a new tab.
    NewAssembly,
    /// Work in a folder: its parts are listed and open as tabs.
    OpenFolder,
    CloseTab,
    NextTab,
    /// Show the open tabs side by side.
    ToggleSplit,
    /// Cut the view open with a plane to see inside.
    ToggleSection,
    /// Pull an assembly's parts apart to show how it goes together, or put it back.
    ToggleExplode,
    /// Start a drawing: of what is on screen if it is saved, else a blank sheet.
    NewDrawing,
    ExportStl,
    ExportStep,
    Undo,
    Redo,
    Palette,
    Sketch,
    SketchFront,
    SketchTop,
    SketchRight,
    Extrude,
    Cut,
    EditSelected,
    DeleteSelected,
    ToggleSuppress,
    Fit,
    ViewFront,
    ViewTop,
    ViewRight,
    ViewIso,
    ToggleProjection,
    Fillet,
    Chamfer,
    Revolve,
    Shell,
    Hole,
    Sweep,
    Loft,
    FeatureLinear,
    FeatureCircular,
    FeatureMirror,
    Offset,
    NormalTo,
    ToggleTheme,
    /// Open or close the assistant.
    ToggleChat,
    /// Step to the next way of drawing the part.
    CycleDisplay,
    Show(Display),
    Tool(Tool),
    Relate(Relation),
    Mirror,
    PatternLinear,
    PatternCircular,
    Construction,
    DeleteInSketch,
    FinishSketch,
    CancelSketch,
}

const ALL_ACTIONS: &[Action] = &[
    Action::Sketch,
    Action::Revolve,
    Action::Sweep,
    Action::Loft,
    Action::FeatureLinear,
    Action::FeatureCircular,
    Action::FeatureMirror,
    Action::Offset,
    Action::Fillet,
    Action::Chamfer,
    Action::Shell,
    Action::Hole,
    Action::SketchFront,
    Action::SketchTop,
    Action::SketchRight,
    Action::Extrude,
    Action::Cut,
    Action::Tool(Tool::Select),
    Action::Tool(Tool::Line),
    Action::Tool(Tool::Centerline),
    Action::Tool(Tool::Rectangle),
    Action::Tool(Tool::CenterRectangle),
    Action::Tool(Tool::Circle),
    Action::Tool(Tool::Circle3),
    Action::Tool(Tool::Arc),
    Action::Tool(Tool::TangentArc),
    Action::Tool(Tool::Arc3),
    Action::Tool(Tool::Polygon),
    Action::Tool(Tool::Slot),
    Action::Tool(Tool::Spline),
    Action::Tool(Tool::Ellipse),
    Action::Tool(Tool::Fillet),
    Action::Tool(Tool::Chamfer),
    Action::Tool(Tool::Trim),
    Action::Mirror,
    Action::PatternLinear,
    Action::PatternCircular,
    Action::Tool(Tool::Dimension),
    Action::Relate(Relation::Horizontal),
    Action::Relate(Relation::Vertical),
    Action::Relate(Relation::Coincident),
    Action::Relate(Relation::Parallel),
    Action::Relate(Relation::Perpendicular),
    Action::Relate(Relation::Equal),
    Action::Relate(Relation::Tangent),
    Action::Relate(Relation::Midpoint),
    Action::Relate(Relation::Symmetric),
    Action::Relate(Relation::Fix),
    Action::Construction,
    Action::FinishSketch,
    Action::CancelSketch,
    Action::EditSelected,
    Action::ToggleSuppress,
    Action::DeleteSelected,
    Action::Undo,
    Action::Redo,
    Action::Fit,
    Action::ViewFront,
    Action::ViewTop,
    Action::ViewRight,
    Action::ViewIso,
    Action::NormalTo,
    Action::ToggleProjection,
    Action::Show(Display::ShadedEdges),
    Action::Show(Display::Shaded),
    Action::Show(Display::HiddenRemoved),
    Action::Show(Display::Wireframe),
    Action::ToggleTheme,
    Action::ToggleChat,
    Action::New,
    Action::Open,
    Action::Save,
    Action::SaveAs,
    Action::NewProject,
    Action::NewAssembly,
    Action::OpenFolder,
    Action::CloseTab,
    Action::NextTab,
    Action::ToggleSplit,
    Action::ToggleSection,
    Action::ToggleExplode,
    Action::NewDrawing,
    Action::ExportStl,
    Action::ExportStep,
];

/// The sketch tools as they sit in the top bar: each group is one button, with
/// its variants behind the arrow next to it.
const TOOL_GROUPS: &[(&str, &[Tool])] = &[
    ("Select", &[Tool::Select]),
    ("Line", &[Tool::Line, Tool::Centerline]),
    ("Rectangle", &[Tool::Rectangle, Tool::CenterRectangle]),
    ("Circle", &[Tool::Circle, Tool::Circle3, Tool::Ellipse]),
    ("Arc", &[Tool::Arc, Tool::TangentArc, Tool::Arc3]),
    ("Polygon", &[Tool::Polygon]),
    ("Slot", &[Tool::Slot]),
    ("Spline", &[Tool::Spline]),
];

/// The three planes every part starts with.
fn origin_planes() -> [(Plane, &'static str, Action); 3] {
    [(Plane::Xy, "Front", Action::SketchFront), (Plane::Xz, "Top", Action::SketchTop), (Plane::Yz, "Right", Action::SketchRight)]
}

const RELATIONS: &[Relation] = &[Relation::Horizontal, Relation::Vertical, Relation::Coincident, Relation::Parallel, Relation::Perpendicular, Relation::Equal, Relation::Tangent, Relation::Midpoint, Relation::Symmetric, Relation::Fix];

impl Action {
    /// Icon and name. Every button, menu and the command search read these, so a command looks the same everywhere.
    fn info(self) -> (&'static str, &'static str) {
        match self {
            Action::New => (icon::FILE_PLUS, "New part"),
            Action::NewProject => (icon::FOLDER_PLUS, "New project…"),
            Action::NewAssembly => (icon::STACK, "New assembly"),
            Action::NewDrawing => (icon::FILE_TEXT, "New drawing"),
            Action::OpenFolder => (icon::FOLDER, "Open project folder…"),
            Action::CloseTab => (icon::X, "Close this tab"),
            Action::NextTab => (icon::ARROW_RIGHT, "Next tab"),
            Action::ToggleSplit => (icon::SQUARES_FOUR, "Tabs side by side"),
            Action::ToggleSection => (icon::SQUARE_HALF, "Section view"),
            Action::ToggleExplode => (icon::ARROWS_OUT, "Exploded view"),
            Action::Open => (icon::FOLDER_OPEN, "Open…"),
            Action::Save => (icon::FLOPPY_DISK, "Save"),
            Action::SaveAs => (icon::FLOPPY_DISK, "Save as…"),
            Action::ExportStl => (icon::EXPORT, "Export STL…"),
            Action::ExportStep => (icon::EXPORT, "Export STEP…"),
            Action::Undo => (icon::ARROW_COUNTER_CLOCKWISE, "Undo"),
            Action::Redo => (icon::ARROW_CLOCKWISE, "Redo"),
            Action::Palette => (icon::MAGNIFYING_GLASS, "Search commands"),
            Action::Sketch => (icon::PENCIL_SIMPLE, "Sketch"),
            Action::SketchFront => (icon::PENCIL_SIMPLE, "Sketch on Front plane"),
            Action::SketchTop => (icon::PENCIL_SIMPLE, "Sketch on Top plane"),
            Action::SketchRight => (icon::PENCIL_SIMPLE, "Sketch on Right plane"),
            Action::Extrude => (icon::ARROW_FAT_LINE_UP, "Extrude"),
            Action::Cut => (icon::SUBTRACT, "Cut"),
            Action::EditSelected => (icon::PENCIL_RULER, "Edit feature"),
            Action::DeleteSelected => (icon::TRASH, "Delete feature"),
            Action::ToggleSuppress => (icon::EYE_SLASH, "Suppress / unsuppress"),
            Action::Fit => (icon::CORNERS_OUT, "Zoom to fit"),
            Action::ViewFront => (icon::SQUARE, "Front view"),
            Action::ViewTop => (icon::SQUARE, "Top view"),
            Action::ViewRight => (icon::SQUARE, "Right view"),
            Action::ViewIso => (icon::CUBE, "Isometric view"),
            Action::ToggleProjection => (icon::PERSPECTIVE, "Perspective / parallel"),
            Action::Tool(Tool::Select) => (icon::CURSOR, "Select"),
            Action::Tool(Tool::Line) => (icon::LINE_SEGMENT, "Line"),
            Action::Tool(Tool::Centerline) => (icon::DOTS_THREE_OUTLINE, "Centerline"),
            Action::Tool(Tool::Rectangle) => (icon::RECTANGLE, "Corner rectangle"),
            Action::Tool(Tool::CenterRectangle) => (icon::RECTANGLE_DASHED, "Center rectangle"),
            Action::Tool(Tool::Circle) => (icon::CIRCLE, "Circle"),
            Action::Tool(Tool::Circle3) => (icon::CIRCLE_NOTCH, "3-point circle"),
            Action::Tool(Tool::Arc) => (icon::ARROW_BEND_UP_RIGHT, "Centerpoint arc"),
            Action::Tool(Tool::TangentArc) => (icon::SPIRAL, "Tangent arc"),
            Action::Tool(Tool::Arc3) => (icon::BEZIER_CURVE, "3-point arc"),
            Action::Tool(Tool::Polygon) => (icon::HEXAGON, "Polygon"),
            Action::Tool(Tool::Slot) => (icon::PILL, "Slot"),
            Action::Tool(Tool::Spline) => (icon::WAVE_SINE, "Spline"),
            Action::Tool(Tool::Ellipse) => (icon::EGG, "Ellipse"),
            Action::Tool(Tool::Fillet) => (icon::ARROW_ELBOW_DOWN_RIGHT, "Sketch fillet"),
            Action::Tool(Tool::Chamfer) => (icon::POLYGON, "Sketch chamfer"),
            Action::Tool(Tool::Trim) => (icon::SCISSORS, "Trim"),
            Action::Fillet => (icon::ARROW_ELBOW_DOWN_RIGHT, "Fillet edges"),
            Action::Revolve => (icon::ARROWS_CLOCKWISE, "Revolve"),
            Action::Shell => (icon::BOUNDING_BOX, "Shell"),
            Action::Hole => (icon::CROSSHAIR, "Hole"),
            Action::Sweep => (icon::WAVE_SINE, "Sweep"),
            Action::Loft => (icon::STACK, "Loft"),
            Action::FeatureLinear => (icon::DOTS_THREE, "Linear pattern of a feature"),
            Action::FeatureCircular => (icon::CIRCLES_THREE, "Circular pattern of a feature"),
            Action::FeatureMirror => (icon::FLIP_HORIZONTAL, "Mirror a feature"),
            Action::Offset => (icon::SQUARES_FOUR, "Offset"),
            Action::Chamfer => (icon::POLYGON, "Chamfer edges"),
            Action::Mirror => (icon::FLIP_HORIZONTAL, "Mirror"),
            Action::PatternLinear => (icon::DOTS_THREE, "Linear pattern"),
            Action::PatternCircular => (icon::CIRCLES_THREE, "Circular pattern"),
            Action::NormalTo => (icon::CUBE_FOCUS, "Normal to"),
            Action::CycleDisplay => (icon::CUBE, "Display style"),
            Action::Show(Display::ShadedEdges) => (icon::CUBE, "Shaded with edges"),
            Action::Show(Display::Shaded) => (icon::SQUARE, "Shaded"),
            Action::Show(Display::HiddenRemoved) => (icon::BOUNDING_BOX, "Hidden lines removed"),
            Action::Show(Display::Wireframe) => (icon::CUBE_TRANSPARENT, "Wireframe"),
            Action::ToggleTheme => (icon::MOON, "Dark / light theme"),
            Action::ToggleChat => (icon::SPARKLE, "Assistant"),
            Action::Relate(Relation::Symmetric) => (icon::FLIP_HORIZONTAL, "Symmetric"),
            Action::Tool(Tool::Dimension) => (icon::RULER, "Dimension"),
            Action::Relate(Relation::Horizontal) => (icon::MINUS, "Horizontal"),
            Action::Relate(Relation::Vertical) => (icon::MINUS, "Vertical"),
            Action::Relate(Relation::Coincident) => (icon::CROSSHAIR, "Coincident"),
            Action::Relate(Relation::Parallel) => (icon::EQUALS, "Parallel"),
            Action::Relate(Relation::Perpendicular) => (icon::ANGLE, "Perpendicular"),
            Action::Relate(Relation::Equal) => (icon::EQUALS, "Equal"),
            Action::Relate(Relation::Tangent) => (icon::CIRCLE_DASHED, "Tangent"),
            Action::Relate(Relation::Midpoint) => (icon::LINE_SEGMENTS, "Midpoint"),
            Action::Relate(Relation::Fix) => (icon::PUSH_PIN, "Fix"),
            Action::Construction => (icon::CIRCLE_DASHED, "Construction geometry"),
            Action::DeleteInSketch => (icon::TRASH, "Delete selection"),
            Action::FinishSketch => (icon::CHECK, "Finish sketch"),
            Action::CancelSketch => (icon::X, "Cancel sketch"),
        }
    }

    fn shortcut(self) -> Option<KeyboardShortcut> {
        let cmd = Modifiers::COMMAND;
        let key = |k| Some(KeyboardShortcut::new(Modifiers::NONE, k));
        match self {
            Action::New => Some(KeyboardShortcut::new(cmd, Key::N)),
            Action::CloseTab => Some(KeyboardShortcut::new(cmd, Key::W)),
            Action::NextTab => Some(KeyboardShortcut::new(Modifiers::CTRL, Key::Tab)),
            Action::Open => Some(KeyboardShortcut::new(cmd, Key::O)),
            Action::Save => Some(KeyboardShortcut::new(cmd, Key::S)),
            Action::SaveAs => Some(KeyboardShortcut::new(cmd | Modifiers::SHIFT, Key::S)),
            Action::ExportStl => Some(KeyboardShortcut::new(cmd, Key::E)),
            Action::Undo => Some(KeyboardShortcut::new(cmd, Key::Z)),
            Action::Redo => Some(KeyboardShortcut::new(cmd | Modifiers::SHIFT, Key::Z)),
            Action::Palette => Some(KeyboardShortcut::new(cmd, Key::K)),
            Action::ToggleChat => Some(KeyboardShortcut::new(cmd, Key::J)),
            Action::FinishSketch => Some(KeyboardShortcut::new(cmd, Key::Enter)),
            Action::Sketch => key(Key::S),
            Action::Extrude => key(Key::E),
            Action::Cut => key(Key::X),
            Action::Fit => key(Key::F),
            Action::ToggleSection => key(Key::X),
            Action::ViewFront => key(Key::Num1),
            Action::ViewTop => key(Key::Num2),
            Action::ViewRight => key(Key::Num3),
            Action::ViewIso => key(Key::Num0),
            Action::ToggleProjection => key(Key::P),
            Action::NormalTo => key(Key::N),
            Action::Show(Display::Wireframe) => key(Key::W),
            Action::Mirror => key(Key::M),
            Action::DeleteSelected | Action::DeleteInSketch => key(Key::Delete),
            Action::Tool(Tool::Line) => key(Key::L),
            Action::Tool(Tool::Rectangle) => key(Key::R),
            Action::Tool(Tool::Circle) => key(Key::C),
            Action::Tool(Tool::Arc) => key(Key::A),
            Action::Tool(Tool::Trim) => key(Key::T),
            Action::Tool(Tool::Dimension) => key(Key::D),
            Action::Relate(Relation::Horizontal) => key(Key::H),
            Action::Relate(Relation::Vertical) => key(Key::V),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum ToastKind {
    Info,
    Good,
    Bad,
}

struct Toast {
    kind: ToastKind,
    text: String,
    detail: Option<String>,
    until: f64,
}

/// A feature open in the inspector. Changes preview live and are kept or dropped as one step.
struct FeatureEdit {
    draft: Feature,
    /// Waiting for a click on the face an extrusion should stop at.
    pick_face: bool,
    /// Put the keyboard in the distance box as soon as the panel opens.
    focus: bool,
    checkpoint: usize,
    error: Option<SprockyError>,
}

struct Palette {
    query: String,
    index: usize,
    focus: bool,
}

pub struct App {
    engine: Engine<OcctKernel>,
    render: Option<eframe::egui_wgpu::RenderState>,
    scene: Option<SceneRenderer>,
    scene_dirty: bool,
    /// The assistant panel, and the door agents come in through.
    chat: Chat,
    /// The body as last drawn.
    last_mesh: Option<sprocky_core::RenderMesh>,
    /// The body as it was before the changes now under review.
    review_base: Option<sprocky_core::RenderMesh>,
    show_changes: bool,
    /// The row of display styles is showing next to its button.
    /// The distance last accepted for an extrusion or cut in this part.
    last_distance: Option<f64>,
    last_size: [u32; 2],
    camera: Camera,
    path: Option<PathBuf>,
    modified: bool,
    selected: Option<String>,
    editing: Option<FeatureEdit>,
    sketch: Option<SketchSession>,
    /// Waiting for a click on a plane to start a sketch there.
    plane_pick: bool,
    selected_plane: Option<usize>,
    hover_plane: Option<usize>,
    tree_hover_plane: Option<usize>,
    /// The flat faces of the body, for pointing at and sketching on.
    faces: FaceMap,
    hover_face: Option<u32>,
    selected_face: Option<u32>,
    /// The edges that can be pointed at: the body's, or while a fillet or chamfer
    /// is being edited, those of the body it is applied to.
    edges: EdgeMap,
    hover_edge: Option<u32>,
    selected_edges: Vec<u32>,
    /// The corner tool last used in a sketch (fillet or chamfer).
    corner_choice: Tool,
    display: Display,
    /// Features whose children are showing in the tree.
    expanded: std::collections::HashSet<String>,
    ctx: egui::Context,
    /// The variant last used in each toolbar group.
    group_choice: Vec<Tool>,
    /// Which set of tools the bar shows.
    ribbon: Ribbon,
    /// The row of display styles is open beside its button in the view.
    display_open: bool,
    /// What kind of work was on screen when the bar last looked: an assembly, a sketch.
    ribbon_seen: (bool, bool),
    /// The bar changed the assembly this frame.
    ribbon_changed: bool,
    /// The last few things done, by name, to say in a report of an unexpected error.
    recent: Vec<String>,
    /// An unexpected error being shown.
    report: Option<crate::report::Report>,
    /// How many frames in a row could not be drawn.
    crash_streak: usize,
    toasts: Vec<Toast>,
    palette: Option<Palette>,
    pending: Vec<Action>,
    now: f64,
    pub demo: Option<String>,
    pub shot: Option<PathBuf>,
    frames: u64,
    shot_taken: bool,
    /// Every open document, in tab order. The one on screen is `None` here: its state is the app's own fields.
    tabs: Vec<Option<Parked>>,
    /// The folder being worked in, its parts, and when they were last listed.
    project: Option<PathBuf>,
    project_files: Vec<PathBuf>,
    project_listed: f64,
    /// A number for the document on screen, and the next one to give out.
    doc_id: u64,
    next_doc: u64,
    /// The tab on screen is an assembly, not a part.
    assembly: Option<crate::assembly_ui::AssemblyDoc>,
    /// The tab on screen is a drawing: a sheet, not a model.
    drawing: Option<crate::drawing_ui::DrawingDoc>,
    /// The assembly was drawn in a new pose without making its faces and edges pickable there yet.
    pose_stale: bool,
    /// In an assembly, which part each triangle of the mesh on screen belongs to.
    tri_owner: Vec<u32>,
    /// A part being dragged in the view: which, the point it is held by (in its own coordinates), and where that point was taken hold of.
    dragging_part: Option<(usize, [f64; 3], Vec3)>,
    /// The corner of a part under the pointer, and an edge that ends there.
    hover_corner: Option<(Vec3, u32)>,
    /// The open tabs are shown side by side.
    split: bool,
    /// The view is cut open by a plane.
    section: Option<Section>,
    /// The assistant itself is moving between tabs, which it may do while it works.
    agent_acting: bool,
    /// The tab the tab row last scrolled into view.
    tab_shown: usize,
    /// The tab being dragged along the bar.
    tab_drag: Option<usize>,
    /// A file being dragged out of the project list, to drop on a drawing.
    file_drag: Option<PathBuf>,
    assembly_demo: bool,
    /// Steps of the side-by-side picture for the documentation still to do.
    split_demo: u8,
}

/// A plane cutting the view open: square to one of the model's axes, somewhere along the part.
#[derive(Clone, Copy, PartialEq)]
struct Section {
    /// 0, 1, 2 for X, Y, Z.
    axis: usize,
    /// Which side is taken away.
    flip: bool,
    /// Where along the part, from -1 (one end) to 1 (the other).
    at: f32,
}

/// A document that is open in a tab but not on screen.
struct Parked {
    engine: Engine<OcctKernel>,
    camera: Camera,
    path: Option<PathBuf>,
    modified: bool,
    selected: Option<String>,
    selected_plane: Option<usize>,
    selected_face: Option<u32>,
    selected_edges: Vec<u32>,
    last_distance: Option<f64>,
    expanded: std::collections::HashSet<String>,
    display: Display,
    assembly: Option<crate::assembly_ui::AssemblyDoc>,
    drawing: Option<crate::drawing_ui::DrawingDoc>,
    id: u64,
    /// The assistant's changes in it that are still waiting for review, and the body before them.
    review: Option<crate::chat::Review>,
    review_base: Option<sprocky_core::RenderMesh>,
    /// Its own renderer, still holding the last picture drawn of it, and that picture's size.
    scene: Option<SceneRenderer>,
    pictured: [u32; 2],
}

fn tab_title(path: &Option<PathBuf>) -> String {
    let name = path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Untitled".into());
    name.trim_end_matches(".json").trim_end_matches(".sprocky").trim_end_matches(".assembly").trim_end_matches(".drawing").to_string()
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::init(&cc.egui_ctx);
        let render = cc.wgpu_render_state.clone();
        let scene = render.as_ref().map(|r| SceneRenderer::new(&r.device));
        Self {
            engine: Engine::new(OcctKernel),
            render,
            scene,
            scene_dirty: true,
            chat: Chat::new(&cc.egui_ctx),
            last_mesh: None,
            review_base: None,
            show_changes: true,
            last_size: [0, 0],
            camera: Camera::default(),
            path: None,
            modified: false,
            selected: None,
            editing: None,
            sketch: None,
            plane_pick: false,
            selected_plane: None,
            hover_plane: None,
            tree_hover_plane: None,
            faces: FaceMap::default(),
            hover_face: None,
            selected_face: None,
            edges: EdgeMap::default(),
            hover_edge: None,
            selected_edges: vec![],
            corner_choice: Tool::Fillet,
            display: Display::ShadedEdges,
            last_distance: None,
            expanded: Default::default(),
            ctx: cc.egui_ctx.clone(),
            group_choice: TOOL_GROUPS.iter().map(|g| g.1[0]).collect(),
            ribbon: Ribbon::Solid,
            display_open: false,
            ribbon_seen: (false, false),
            ribbon_changed: false,
            recent: vec![],
            report: None,
            crash_streak: 0,
            toasts: vec![],
            palette: None,
            pending: vec![],
            now: 0.0,
            demo: std::env::var("SPROCKY_DEMO").ok(),
            shot: std::env::var_os("SPROCKY_SHOT").map(PathBuf::from),
            frames: 0,
            shot_taken: false,
            tabs: vec![None],
            // SPROCKY_PROJECT opens the app in a project folder.
            project: std::env::var_os("SPROCKY_PROJECT").map(PathBuf::from).filter(|p| p.is_dir()),
            project_files: vec![],
            project_listed: f64::NEG_INFINITY,
            doc_id: 0,
            next_doc: 1,
            assembly: None,
            drawing: None,
            pose_stale: false,
            tri_owner: vec![],
            dragging_part: None,
            hover_corner: None,
            split: false,
            section: None,
            agent_acting: false,
            tab_shown: usize::MAX,
            tab_drag: None,
            file_drag: None,
            split_demo: 0,
            assembly_demo: false,
        }
    }

    // --- model access ---------------------------------------------------------

    fn toast(&mut self, kind: ToastKind, text: impl Into<String>, detail: Option<String>) {
        self.toasts.push(Toast { kind, text: text.into(), detail, until: self.now + 6.0 });
    }

    /// Run a model command. On failure nothing changed, and the reason is shown.
    fn exec(&mut self, command: Command) -> bool {
        let response = self.engine.apply(command);
        match response.error {
            None => {
                self.modified = true;
                self.refresh_mesh();
                true
            }
            Some(e) => {
                self.toast(ToastKind::Bad, e.message, e.hint);
                false
            }
        }
    }

    /// Draw the assembly's parts where they now are, while they are moving: quicker than making them pickable each frame.
    fn pose_assembly(&mut self) {
        let Some(doc) = &mut self.assembly else { return };
        let (mesh, owner) = doc.merged();
        if let (Some(scene), Some(render)) = (&mut self.scene, &self.render) {
            let tints: Vec<u8> = owner.iter().map(|o| 3 + (*o % 8) as u8).collect();
            scene.set_mesh(&render.device, mesh.as_ref(), &self.faces.triangle_face, &tints);
            self.camera.scene = scene.bounds.unwrap_or((Vec3::ZERO, 100.0));
        }
        self.hover_face = None;
        self.selected_face = None;
        self.hover_edge = None;
        self.selected_edges.clear();
        self.last_mesh = mesh;
        self.pose_stale = true;
        self.scene_dirty = true;
    }

    /// Show the assembly on screen: every part where its mates put it.
    fn refresh_assembly(&mut self) {
        self.pose_stale = false;
        let Some(doc) = &mut self.assembly else { return };
        let (mesh, owner) = doc.merged();
        self.faces = mesh.as_ref().map(|m| FaceMap::build_with(m, &owner)).unwrap_or_default();
        self.edges = mesh.as_ref().map(EdgeMap::build).unwrap_or_default();
        self.hover_face = None;
        self.selected_face = None;
        self.hover_edge = None;
        self.selected_edges.clear();
        if let (Some(scene), Some(render)) = (&mut self.scene, &self.render) {
            // Each part in its own colour.
            let tints: Vec<u8> = owner.iter().map(|o| 3 + (*o % 8) as u8).collect();
            scene.set_mesh(&render.device, mesh.as_ref(), &self.faces.triangle_face, &tints);
            self.camera.scene = scene.bounds.unwrap_or((Vec3::ZERO, 100.0));
        }
        self.tri_owner = owner;
        self.last_mesh = mesh;
        self.scene_dirty = true;
    }

    fn refresh_mesh(&mut self) {
        if self.drawing.is_some() {
            // A sheet, not a model: nothing for the 3D view.
            self.faces = FaceMap::default();
            self.edges = EdgeMap::default();
            self.last_mesh = None;
            if let (Some(scene), Some(render)) = (&mut self.scene, &self.render) {
                scene.set_mesh(&render.device, None, &[], &[]);
            }
            self.scene_dirty = true;
            return;
        }
        if self.assembly.is_some() {
            return self.refresh_assembly();
        }
        let tolerance = self
            .engine
            .state()
            .body
            .map(|b| {
                let d: f64 = (0..3).map(|k| (b.bbox_max[k] - b.bbox_min[k]).powi(2)).sum::<f64>().sqrt();
                (d * 0.0015).clamp(0.01, 0.5)
            })
            .unwrap_or(0.05);
        // Seams (the line a kernel runs down every cylinder) are not edges of the shape: they are neither drawn nor picked.
        let unseamed = |mut mesh: sprocky_core::RenderMesh| {
            crate::outline::without_seams(&mut mesh);
            mesh
        };
        let mesh = self.engine.render_mesh(tolerance).and_then(Result::ok).map(unseamed);
        self.faces = mesh.as_ref().map(FaceMap::build).unwrap_or_default();
        self.hover_face = None;
        self.selected_face = None;
        // While a fillet or chamfer is open, the edges to pick from are those it is applied to.
        let blend = self.editing.as_ref().filter(|e| matches!(e.draft.kind, FeatureKind::Fillet { .. } | FeatureKind::Chamfer { .. })).map(|e| e.draft.id.clone());
        let before = blend.and_then(|id| self.engine.render_mesh_before(&id, tolerance)).and_then(Result::ok).map(unseamed);
        self.edges = before.as_ref().or(mesh.as_ref()).map(EdgeMap::build).unwrap_or_default();
        self.hover_edge = None;
        self.selected_edges.clear();
        // With changes under review, what they added and cut away is tinted.
        let changes = match (&self.review_base, &mesh) {
            (Some(before), Some(after)) if self.show_changes => crate::ghost::diff(before, after, tolerance as f32),
            _ => vec![],
        };
        if let (Some(scene), Some(render)) = (&mut self.scene, &self.render) {
            scene.set_mesh(&render.device, mesh.as_ref(), &self.faces.triangle_face, &changes);
            self.camera.scene = scene.bounds.unwrap_or((Vec3::ZERO, 100.0));
        }
        self.last_mesh = mesh;
        self.scene_dirty = true;
    }

    fn sketch_ids(&self) -> Vec<String> {
        self.engine.features().iter().filter(|f| matches!(f.kind, FeatureKind::Sketch { .. })).map(|f| f.id.clone()).collect()
    }

    fn fresh_name(&self, base: &str) -> String {
        (1..).map(|n| format!("{base}{n}")).find(|name| !self.engine.features().iter().any(|f| &f.id == name)).expect("a free name exists")
    }

    fn has_body(&self) -> bool {
        self.engine.body().is_some()
    }

    fn title(&self) -> String {
        let name = self.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Untitled".into());
        format!("{name}{}", if self.modified { " •" } else { "" })
    }

    /// Each tab's name, whether it is an assembly, unsaved changes, and changes waiting for review; the one on screen last in the tuple.
    fn tab_facts(&self) -> Vec<(String, bool, bool, bool, bool)> {
        self.tabs
            .iter()
            .map(|tab| match tab {
                Some(doc) => (if doc.drawing.is_some() && doc.path.is_none() { "New drawing".to_string() } else if doc.assembly.is_some() && doc.path.is_none() { "New assembly".to_string() } else { tab_title(&doc.path) }, doc.assembly.is_some(), doc.modified, doc.review.is_some(), false),
                None => (if self.drawing.is_some() && self.path.is_none() { "New drawing".to_string() } else if self.assembly.is_some() && self.path.is_none() { "New assembly".to_string() } else { tab_title(&self.path) }, self.assembly.is_some(), self.modified, self.chat.reviewing(), true),
            })
            .collect()
    }

    /// Bring a tab or a project file on screen by name, for an agent. Says what happened.
    fn open_by_name(&mut self, name: &str) -> Result<String, String> {
        let wanted = name.trim().trim_end_matches(".json").trim_end_matches(".sprocky").trim_end_matches(".assembly");
        let facts = self.tab_facts();
        if let Some(index) = facts.iter().position(|f| f.0.eq_ignore_ascii_case(wanted)) {
            if !facts[index].4 {
                self.switch_tab(index);
            }
            return Ok(format!("“{}” is on screen.", facts[index].0));
        }
        let folder = self.chat.project.clone().filter(|f| !f.as_os_str().is_empty()).ok_or("There is no project folder, and no tab of that name.")?;
        let Some(file) = crate::project::find(&folder, wanted) else {
            let have: Vec<String> = crate::project::files(&folder).iter().map(|f| crate::project::name_of(&folder, f)).map(|n| tab_title(&Some(PathBuf::from(n)))).collect();
            return Err(format!("There is no part or assembly called “{wanted}”. The project has: {}.", have.join(", ")));
        };
        self.open_path(file.clone());
        if self.path.as_ref() == Some(&file) {
            Ok(format!("Opened “{wanted}” from the project; it is on screen."))
        } else {
            Err(format!("“{wanted}” could not be opened."))
        }
    }

    /// Rename a part or assembly of the project, or move it into a folder of it, and keep everything that is
    /// open pointing at it: tabs, and the assemblies that use it.
    fn rename_file(&mut self, from: &str, to: &str) -> Result<String, String> {
        let folder = self.chat.project.clone().filter(|f| !f.as_os_str().is_empty()).ok_or("There is no project folder to rename files in.")?;
        let done = crate::project::rename(&folder, from, to)?;
        let moved = |path: &mut Option<PathBuf>| {
            if path.as_ref().is_some_and(|p| crate::project::tidy(p) == crate::project::tidy(&done.from)) {
                *path = Some(done.to.clone());
            }
        };
        moved(&mut self.path);
        let own = self.path.clone();
        if let Some(doc) = &mut self.assembly {
            doc.file_renamed(own.as_deref(), &done.from, &done.to);
        }
        if let Some(doc) = &mut self.drawing {
            doc.file_renamed(own.as_deref(), &done.from, &done.to);
        }
        for tab in self.tabs.iter_mut().flatten() {
            moved(&mut tab.path);
            let own = tab.path.clone();
            if let Some(doc) = &mut tab.assembly {
                doc.file_renamed(own.as_deref(), &done.from, &done.to);
            }
            if let Some(doc) = &mut tab.drawing {
                doc.file_renamed(own.as_deref(), &done.from, &done.to);
            }
        }
        self.project_listed = f64::NEG_INFINITY;
        let used = if done.assemblies.is_empty() { String::new() } else { format!(" {} that used it now {} it there.", if done.assemblies.len() == 1 { "1 assembly".to_string() } else { format!("{} assemblies", done.assemblies.len()) }, if done.assemblies.len() == 1 { "finds" } else { "find" }) };
        Ok(format!("“{}” is now “{}”.{used}", crate::project::name_of(&folder, &done.from), crate::project::name_of(&folder, &done.to)))
    }

    /// A part was saved: every open assembly that uses it shows the new shape.
    fn part_saved(&mut self, file: &std::path::Path) {
        // Drawings that show it are made again from the new shape.
        for doc in self.tabs.iter_mut().flatten().filter_map(|d| d.drawing.as_mut()).chain(self.drawing.as_mut()) {
            doc.file_changed(file);
        }
        for doc in self.tabs.iter_mut().flatten().filter_map(|d| d.assembly.as_mut()) {
            doc.part_saved(file);
        }
        if self.assembly.as_mut().is_some_and(|doc| doc.part_saved(file)) {
            self.refresh_mesh();
        }
    }

    /// Where new projects go unless the person chooses elsewhere: Documents/SprockyCAD.
    fn projects_home() -> PathBuf {
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
        home.join("Documents").join("SprockyCAD")
    }

    /// Save the part on screen where an agent asked, and tell it how that went.
    fn save_for_agent(&mut self, path: PathBuf) -> sprocky_ai::ToolResult {
        if !path.is_absolute() {
            return sprocky_ai::ToolResult::failed("There is no project folder to save into. Call `new_project` first.");
        }
        let response = self.engine.apply(Command::Save { path: path.to_string_lossy().into_owned() });
        match response.error {
            None => {
                let name = tab_title(&Some(path.clone()));
                self.part_saved(&path);
                self.path = Some(path);
                self.modified = false;
                self.project_listed = f64::NEG_INFINITY;
                sprocky_ai::ToolResult::ok(format!("Saved as “{name}” in the project folder."))
            }
            Some(e) => sprocky_ai::ToolResult::failed(e.message),
        }
    }

    // --- tabs -------------------------------------------------------------------

    fn active_tab(&self) -> usize {
        self.tabs.iter().position(Option::is_none).unwrap_or(0)
    }

    /// Why the document on screen cannot be left just now, if it cannot.
    fn held_here(&self) -> Option<&'static str> {
        if self.sketch.is_some() || self.editing.is_some() {
            Some("Finish or cancel what you are editing first.")
        } else if self.chat.working() && !self.agent_acting {
            Some("The assistant is still working on this part. Stop it, or wait.")
        } else {
            None
        }
    }

    /// Take the document off the screen, leaving an empty one in its place.
    fn park(&mut self) -> Parked {
        self.hover_face = None;
        self.hover_edge = None;
        self.hover_plane = None;
        self.plane_pick = false;
        let (review, review_base) = (self.chat.take_review(), self.review_base.take());
        let id = std::mem::replace(&mut self.doc_id, self.next_doc);
        self.next_doc += 1;
        self.chat.active_doc = self.doc_id;
        self.last_mesh = None;
        self.faces = FaceMap::default();
        self.edges = EdgeMap::default();
        Parked {
            engine: std::mem::replace(&mut self.engine, Engine::new(OcctKernel)),
            camera: std::mem::take(&mut self.camera),
            path: self.path.take(),
            modified: std::mem::take(&mut self.modified),
            selected: self.selected.take(),
            selected_plane: self.selected_plane.take(),
            selected_face: self.selected_face.take(),
            selected_edges: std::mem::take(&mut self.selected_edges),
            last_distance: self.last_distance.take(),
            expanded: std::mem::take(&mut self.expanded),
            display: self.display,
            assembly: self.assembly.take(),
            drawing: self.drawing.take(),
            id,
            review,
            review_base,
            pictured: self.last_size,
            scene: {
                let fresh = self.render.as_ref().map(|r| SceneRenderer::new(&r.device));
                std::mem::replace(&mut self.scene, fresh)
            },
        }
    }

    fn show(&mut self, doc: Parked) {
        self.engine = doc.engine;
        self.camera = doc.camera;
        self.path = doc.path;
        self.modified = doc.modified;
        self.selected = doc.selected;
        self.selected_plane = doc.selected_plane;
        self.last_distance = doc.last_distance;
        self.expanded = doc.expanded;
        self.display = doc.display;
        self.assembly = doc.assembly;
        self.drawing = doc.drawing;
        self.doc_id = doc.id;
        self.chat.active_doc = doc.id;
        self.chat.put_review(doc.review);
        self.review_base = doc.review_base;
        if doc.scene.is_some() {
            self.scene = doc.scene;
        }
        self.refresh_mesh();
        // The faces and edges are numbered afresh by the same mesh, so the selection still holds.
        self.selected_face = doc.selected_face;
        self.selected_edges = doc.selected_edges;
    }

    fn switch_tab(&mut self, to: usize) {
        let from = self.active_tab();
        if to == from || to >= self.tabs.len() {
            return;
        }
        if let Some(why) = self.held_here() {
            return self.toast(ToastKind::Info, why, None);
        }
        let Some(doc) = self.tabs[to].take() else { return };
        self.tabs[from] = Some(self.park());
        self.show(doc);
    }

    /// A new, empty part in a tab of its own.
    fn new_tab(&mut self) {
        if let Some(why) = self.held_here() {
            return self.toast(ToastKind::Info, why, None);
        }
        let from = self.active_tab();
        self.tabs[from] = Some(self.park());
        self.tabs.push(None);
        self.refresh_mesh();
    }

    fn close_tab(&mut self, index: usize) {
        let active = self.active_tab();
        if index >= self.tabs.len() {
            return;
        }
        if index == active {
            if let Some(why) = self.held_here() {
                return self.toast(ToastKind::Info, why, None);
            }
        }
        let (modified, name) = match &self.tabs[index] {
            Some(doc) => (doc.modified, tab_title(&doc.path)),
            None => (self.modified, tab_title(&self.path)),
        };
        if modified && self.shot.is_none() {
            let answer = rfd::MessageDialog::new().set_title("Close without saving?").set_description(format!("{name} has changes that have not been saved. Close it and lose them?")).set_buttons(rfd::MessageButtons::OkCancel).show();
            if answer != rfd::MessageDialogResult::Ok {
                return;
            }
        }
        if index != active {
            self.tabs.remove(index);
            return;
        }
        drop(self.park());
        if self.tabs.len() == 1 {
            // The last one: leave an empty part rather than no window.
            return self.refresh_mesh();
        }
        self.tabs.remove(active);
        let next = active.min(self.tabs.len() - 1);
        if let Some(doc) = self.tabs[next].take() {
            self.show(doc);
        }
    }

    /// Open a part: in the tab it already has, in this tab if it is empty, else in a new one.
    fn open_path(&mut self, path: PathBuf) {
        if let Some(open) = self.tabs.iter().position(|t| t.as_ref().is_some_and(|d| d.path.as_ref() == Some(&path))) {
            return self.switch_tab(open);
        }
        if self.path.as_ref() == Some(&path) {
            return;
        }
        let blank = self.path.is_none() && !self.modified && self.engine.features().is_empty() && self.assembly.is_none() && self.drawing.is_none();
        if path.to_string_lossy().ends_with(".drawing.json") {
            match crate::drawing_ui::DrawingDoc::open(&path) {
                Ok(doc) => {
                    if !blank {
                        if self.held_here().is_some() {
                            return self.new_tab(); // says why not
                        }
                        self.new_tab();
                    }
                    self.drawing = Some(doc);
                    self.path = Some(path);
                    self.modified = false;
                    self.refresh_mesh();
                }
                Err(e) => self.toast(ToastKind::Bad, format!("{}: {e}", tab_title(&Some(path))), None),
            }
            return;
        }
        if path.to_string_lossy().ends_with(".assembly.json") {
            match crate::assembly_ui::AssemblyDoc::open(&path) {
                Ok(doc) => {
                    if !blank {
                        if self.held_here().is_some() {
                            return self.new_tab(); // says why not
                        }
                        self.new_tab();
                    }
                    self.assembly = Some(doc);
                    self.path = Some(path);
                    self.modified = false;
                    self.refresh_mesh();
                    self.fit(Some(iso_rotation()));
                }
                Err(e) => self.toast(ToastKind::Bad, format!("{}: {e}", tab_title(&Some(path))), None),
            }
            return;
        }
        if !blank {
            if self.held_here().is_some() {
                return self.new_tab(); // says why not
            }
            self.new_tab();
        }
        if self.exec(Command::Open { path: path.to_string_lossy().into_owned() }) {
            self.last_distance = None;
            self.path = Some(path);
            self.modified = false;
            self.selected = None;
            self.fit(Some(iso_rotation()));
        } else if !blank {
            self.close_tab(self.active_tab());
        }
    }

    /// The row of open documents under the toolbar.
    fn tab_bar(&mut self, ui: &mut egui::Ui) {
        let active = self.active_tab();
        let (mut go, mut close, mut swap, mut tear) = (None, Vec::new(), None, None);
        let jump = std::mem::replace(&mut self.tab_shown, active) != active;
        let bar = ui.max_rect();
        let count = self.tabs.len();
        ui.horizontal_centered(|ui| {
            // "Side by side" keeps its place at the right; the tabs scroll in what is left.
            let side = if self.tabs.len() > 1 || self.split { 118.0 } else { 0.0 };
            let room = (ui.available_width() - side).max(60.0);
            let over = ui.rect_contains_pointer(ui.max_rect());
            egui::ScrollArea::horizontal().max_width(room).auto_shrink([false, false]).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).scroll_source(egui::scroll_area::ScrollSource { drag: egui::scroll_area::DragScroll::Never, ..egui::scroll_area::ScrollSource::ALL }).show(ui, |ui| {
                // An ordinary mouse wheel scrolls the tabs sideways.
                let wheel = ui.input(|i| i.smooth_scroll_delta);
                if over && wheel.y != 0.0 && wheel.x == 0.0 {
                    ui.scroll_with_delta(egui::vec2(wheel.y, 0.0));
                }
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let mut pills: Vec<Rect> = Vec::with_capacity(count);
                    for (i, tab) in self.tabs.iter().enumerate() {
                        let (path, modified, together, sheet) = match tab {
                            Some(doc) => (&doc.path, doc.modified, doc.assembly.is_some(), doc.drawing.is_some()),
                            None => (&self.path, self.modified, self.assembly.is_some(), self.drawing.is_some()),
                        };
                        let on = i == active;
                        let title = if sheet && path.is_none() { "New drawing".to_string() } else if together && path.is_none() { "New assembly".to_string() } else { tab_title(path) };
                        let text = RichText::new(format!("{}  {}{}", if sheet { icon::FILE_TEXT } else if together { icon::STACK } else { icon::CUBE }, title, if modified { "  •" } else { "" })).size(12.5).color(if on { theme::text() } else { theme::muted() });
                        // One pill holds the name and its close button, so it is plain which tab the × belongs to.
                        let held = self.tab_drag == Some(i);
                        let pill = egui::Frame::new()
                            .fill(if on { theme::viewport() } else if held { theme::hover() } else { Color32::TRANSPARENT })
                            .stroke(Stroke::new(1.0, if on || held { theme::border() } else { Color32::TRANSPARENT }))
                            .corner_radius(5.0)
                            .inner_margin(egui::Margin { left: 8, right: 4, top: 2, bottom: 2 })
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let name = ui.add(egui::Label::new(text).selectable(false).sense(Sense::click_and_drag()));
                                let shut = ui.add(egui::Button::new(RichText::new(icon::X).size(10.0).color(if on { theme::muted() } else { theme::faint() })).frame(false).min_size(egui::vec2(16.0, 18.0))).on_hover_text("Close");
                                (name, shut.clicked())
                            });
                        let (name, shut) = pill.inner;
                        pills.push(pill.response.rect);
                        if on && jump {
                            pill.response.scroll_to_me(Some(Align::Center));
                        }
                        if name.clicked() {
                            go = Some(i);
                        }
                        if name.middle_clicked() || shut {
                            close.push(i);
                        }
                        if name.drag_started() {
                            self.tab_drag = Some(i);
                        }
                        let name = name.on_hover_text(path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "Not saved yet".into()));
                        name.context_menu(|ui| {
                            ui.set_min_width(170.0);
                            if ui.button("Close").clicked() {
                                close.push(i);
                                ui.close();
                            }
                            if ui.add_enabled(count > 1, egui::Button::new("Close others")).clicked() {
                                close.extend((0..count).filter(|&k| k != i));
                                ui.close();
                            }
                            if ui.add_enabled(i > 0, egui::Button::new("Close all to the left")).clicked() {
                                close.extend(0..i);
                                ui.close();
                            }
                            if ui.add_enabled(i + 1 < count, egui::Button::new("Close all to the right")).clicked() {
                                close.extend(i + 1..count);
                                ui.close();
                            }
                            ui.separator();
                            if ui.add_enabled(count > 1, egui::Button::new("Show side by side")).clicked() {
                                tear = Some(i);
                                ui.close();
                            }
                        });
                    }
                    // The drag is followed by which tab it is, not by the widget under the pointer: once two tabs
                    // change places the widget that began the drag belongs to the other one.
                    let (down, at) = ui.input(|i| (i.pointer.primary_down(), i.pointer.latest_pos()));
                    if let Some(i) = self.tab_drag.filter(|&i| i < count) {
                        if down {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                            if let Some(at) = at.filter(|p| p.y <= bar.bottom() + 24.0) {
                                // It changes places with a neighbour once the pointer is past that neighbour's middle.
                                if i > 0 && at.x < pills[i - 1].center().x {
                                    swap = Some((i, i - 1));
                                } else if i + 1 < count && at.x > pills[i + 1].center().x {
                                    swap = Some((i, i + 1));
                                }
                            }
                        } else {
                            self.tab_drag = None;
                            // Let go over the view: show the tabs side by side, with this one in hand.
                            if at.is_some_and(|p| p.y > bar.bottom() + 24.0) && count > 1 {
                                tear = Some(i);
                            }
                        }
                    } else {
                        self.tab_drag = None;
                    }
                    ui.add_space(2.0);
                    // One button for everything new.
                    ui.menu_button(RichText::new(icon::PLUS).size(13.0).color(theme::muted()), |ui| {
                        ui.set_min_width(170.0);
                        for (action, glyph, label, hint) in [
                            (Action::New, icon::CUBE, "New part", "An empty part in a new tab"),
                            (Action::NewAssembly, icon::STACK, "New assembly", "Put saved parts together with mates"),
                            (Action::NewDrawing, icon::FILE_TEXT, "New drawing", "Views of what is on screen on a sheet, or a blank sheet to draw on"),
                        ] {
                            if ui.add_enabled(self.enabled(action), egui::Button::new(format!("{glyph}  {label}"))).on_hover_text(hint).clicked() {
                                self.pending.push(action);
                                ui.close();
                            }
                        }
                    })
                    .response
                    .on_hover_text("New part, assembly or drawing");
                });
            });
            if side > 0.0 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let text = RichText::new(format!("{}  Side by side", icon::SQUARES_FOUR)).size(12.0).color(if self.split { theme::accent() } else { theme::muted() });
                    if ui.add(egui::Button::new(text).frame(false)).on_hover_text("Show the open tabs next to each other. Click one to work in it. Dragging a tab down into the view does the same.").clicked() {
                        self.pending.push(Action::ToggleSplit);
                    }
                });
            }
        });
        if let Some((from, to)) = swap {
            self.move_tab(from, to);
        } else if !close.is_empty() {
            self.close_tabs(close);
        } else if let Some(i) = tear {
            self.switch_tab(i);
            self.split = true;
        } else if let Some(i) = go {
            self.switch_tab(i);
        }
    }

    /// A tab changes places with another; what is on screen stays on screen.
    fn move_tab(&mut self, from: usize, to: usize) {
        if from < self.tabs.len() && to < self.tabs.len() && from != to {
            self.tabs.swap(from, to);
            self.tab_shown = self.active_tab();
            if self.tab_drag == Some(from) {
                self.tab_drag = Some(to);
            }
        }
    }

    /// Close several tabs. Each one with unsaved changes still asks, and stays if the answer is no.
    fn close_tabs(&mut self, mut which: Vec<usize>) {
        // From the right, so the places of those still to close do not shift.
        which.sort_unstable_by(|a, b| b.cmp(a));
        which.dedup();
        for index in which {
            self.close_tab(index);
        }
    }

    /// The middle of the window: the part being worked on, and with "side by side"
    /// on, up to three other tabs next to it as they last looked.
    fn views(&mut self, ui: &mut egui::Ui) {
        if !self.split || self.tabs.len() < 2 {
            return self.viewport(ui);
        }
        let active = self.active_tab();
        // The active tab and its neighbours, in tab order, four at most.
        let first = active.saturating_sub(1).min(self.tabs.len().saturating_sub(4));
        let shown: Vec<usize> = (first..self.tabs.len()).take(4).collect();
        let area = ui.available_rect_before_wrap();
        let columns = if shown.len() == 2 { 2 } else { 2.min(shown.len()) };
        let rows = shown.len().div_ceil(columns);
        let cell = egui::vec2(area.width() / columns as f32, area.height() / rows as f32);
        let mut go = None;
        for (k, &tab) in shown.iter().enumerate() {
            // An odd one out on the last row takes the whole row.
            let alone = shown.len() == 3 && k == 2;
            let min = area.min + egui::vec2((k % columns) as f32 * cell.x, (k / columns) as f32 * cell.y);
            let pane = Rect::from_min_size(min, if alone { egui::vec2(area.width(), cell.y) } else { cell }).shrink(1.0);
            match &self.tabs[tab] {
                None => {
                    ui.scope_builder(egui::UiBuilder::new().max_rect(pane), |ui| self.viewport(ui));
                    ui.painter().rect_stroke(pane, 0.0, Stroke::new(1.5, theme::accent()), egui::StrokeKind::Inside);
                }
                Some(doc) => {
                    let painter = ui.painter_at(pane);
                    painter.rect_filled(pane, 0.0, theme::viewport());
                    if let Some(picture) = doc.scene.as_ref().and_then(SceneRenderer::texture).filter(|_| doc.pictured[0] > 0 && doc.pictured[1] > 0) {
                        let size = egui::vec2(doc.pictured[0] as f32, doc.pictured[1] as f32);
                        let fitted = Rect::from_center_size(pane.center(), size * (pane.width() / size.x).min(pane.height() / size.y));
                        painter.image(picture, fitted, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                    } else {
                        // Nothing drawn for it yet (a drawing, or a tab not looked at): say how to get to it.
                        painter.text(pane.center(), Align2::CENTER_CENTER, "Click to show it here", FontId::proportional(12.5), theme::faint());
                    }
                    painter.rect_stroke(pane, 0.0, Stroke::new(1.0, theme::border()), egui::StrokeKind::Inside);
                    painter.text(pane.left_top() + egui::vec2(12.0, 10.0), Align2::LEFT_TOP, format!("{}  {}{}", if doc.drawing.is_some() { icon::FILE_TEXT } else if doc.assembly.is_some() { icon::STACK } else { icon::CUBE }, tab_title(&doc.path), if doc.modified { "  •" } else { "" }), FontId::proportional(12.5), theme::muted());
                    let response = ui.interact(pane, ui.scope_id().with(("pane", tab)), Sense::click());
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Click to work in this one").clicked() {
                        go = Some(tab);
                    }
                }
            }
        }
        if let Some(tab) = go {
            self.switch_tab(tab);
        }
    }

    /// The parts in the project folder, above the feature tree.
    fn project_list(&mut self, ui: &mut egui::Ui) {
        let Some(folder) = self.project.clone() else {
            // No project yet: offer to start or open one, since that is where everything is kept.
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new(format!("{}  No project", icon::FOLDER)).size(12.0).color(theme::muted())).on_hover_text("A project is a folder that keeps a design's parts, assemblies and the assistant's notes together.");
            });
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                if ui.add(egui::Button::new(RichText::new(format!("{}  New…", icon::FOLDER_PLUS)).size(12.0))).on_hover_text("Create a folder for a new design").clicked() {
                    self.pending.push(Action::NewProject);
                }
                if ui.add(egui::Button::new(RichText::new("Open…").size(12.0))).on_hover_text("Work in an existing folder").clicked() {
                    self.pending.push(Action::OpenFolder);
                }
            });
            ui.add_space(6.0);
            ui.separator();
            return;
        };
        if self.now - self.project_listed > 2.0 {
            self.project_listed = self.now;
            self.project_files = crate::project::files(&folder);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label(RichText::new(format!("{}  {}", icon::FOLDER, folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())).size(12.0).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(6.0);
                if ui.add(egui::Button::new(RichText::new(icon::X).size(10.0).color(theme::faint())).frame(false)).on_hover_text("Stop showing this folder").clicked() {
                    self.project = None;
                }
            });
        });
        let mut open = None;
        let mut rename: Option<(String, String)> = None;
        let (mut drag, mut draw) = (None, None);
        let on_sheet = self.drawing.is_some();
        for file in &self.project_files {
            let here = self.path.as_ref() == Some(file);
            let name = crate::project::name_of(&folder, file);
            let glyph = if file.to_string_lossy().ends_with(".assembly.json") { icon::STACK } else if file.to_string_lossy().ends_with(".drawing.json") { icon::FILE_TEXT } else { icon::CUBE };
            let label = RichText::new(format!("{glyph}  {name}")).color(if here { theme::text() } else { theme::muted() });
            let sheet = file.to_string_lossy().ends_with(".drawing.json");
            let row = ui.add(egui::Button::new(label).fill(if here { theme::accent_wash() } else { Color32::TRANSPARENT }).frame(here).min_size(egui::vec2(ui.available_width(), theme::ROW)).right_text("").sense(Sense::click_and_drag()));
            if row.clicked() {
                open = Some(file.clone());
            }
            // A part or assembly can be dragged onto a drawing.
            if row.drag_started() && !sheet {
                drag = Some(file.clone());
            }
            let row = if on_sheet && !sheet { row.on_hover_text("Drag onto the sheet to add views of it") } else { row };
            // Right-click: a new name, or `folder/name` to move it.
            row.context_menu(|ui| {
                ui.set_min_width(240.0);
                if !sheet {
                    if ui.button(format!("{}  New drawing of this", icon::FILE_TEXT)).clicked() {
                        draw = Some(file.clone());
                        ui.close();
                    }
                    ui.separator();
                }
                ui.label(RichText::new("Rename or move").size(12.0).color(theme::muted()));
                let draft = ui.scope_id().with(("rename", file));
                let mut text = ui.data_mut(|d| d.get_temp::<String>(draft)).unwrap_or_else(|| name.clone());
                let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(f32::INFINITY));
                ui.label(RichText::new("Write folder/name to put it in a folder.").size(11.0).color(theme::faint()));
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if (ui.button("Rename").clicked() || enter) && text.trim() != name {
                    rename = Some((name.clone(), text.clone()));
                    ui.data_mut(|d| d.remove::<String>(draft));
                    ui.close();
                } else {
                    ui.data_mut(|d| d.insert_temp(draft, text));
                }
            });
        }
        if drag.is_some() {
            self.file_drag = drag;
        }
        if let Some(file) = self.file_drag.clone() {
            let (down, at) = ui.input(|i| (i.pointer.primary_down(), i.pointer.latest_pos()));
            let panel = ui.clip_rect();
            if down {
                // Its name follows the pointer.
                if let Some(at) = at {
                    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("file drag")));
                    let words = painter.layout_no_wrap(format!("{}  {}", icon::CUBE, crate::project::name_of(&folder, &file)), FontId::proportional(12.5), theme::text());
                    let frame = Rect::from_min_size(at + egui::vec2(12.0, 8.0), words.size() + egui::vec2(14.0, 8.0));
                    painter.rect_filled(frame, 5.0, theme::raised());
                    painter.rect_stroke(frame, 5.0, Stroke::new(1.0, theme::border()), egui::StrokeKind::Inside);
                    painter.galley(frame.min + egui::vec2(7.0, 4.0), words, theme::text());
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                }
            } else {
                self.file_drag = None;
                if at.is_some_and(|p| !panel.contains(p)) {
                    match &mut self.drawing {
                        Some(doc) => {
                            doc.drop_file(&crate::project::relative(&doc.folder.clone(), &file));
                            self.ribbon = Ribbon::Drawing;
                        }
                        None => self.toast(ToastKind::Info, "Open a drawing first", Some("A part dragged onto a drawing gets its views there. Right-click the part for a new drawing of it.".into())),
                    }
                }
            }
        }
        if let Some(file) = draw.filter(|_| self.held_here().is_none()) {
            let name = crate::project::name_of(&folder, &file);
            self.new_tab();
            self.drawing = Some(crate::drawing_ui::DrawingDoc::of_file(folder.clone(), &crate::project::relative(&folder, &file), &name));
            self.modified = true;
            self.refresh_mesh();
        }
        if let Some((from, to)) = rename {
            match self.rename_file(&from, &to) {
                Ok(said) => self.toast(ToastKind::Good, said, None),
                Err(why) => self.toast(ToastKind::Bad, "Not renamed", Some(why)),
            }
        }
        if self.project_files.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new("No parts here yet. Save one into this folder.").size(12.0).color(theme::faint()));
            });
        }
        ui.add_space(6.0);
        ui.separator();
        if let Some(file) = open {
            self.open_path(file);
        }
    }

    // --- actions ----------------------------------------------------------------

    fn enabled(&self, action: Action) -> bool {
        // A drawing is a sheet: files, tabs and the assistant apply, and its own undo.
        if let Some(doc) = &self.drawing {
            return match action {
                Action::Undo => doc.can_undo(),
                Action::New | Action::NewProject | Action::NewAssembly | Action::NewDrawing | Action::Open | Action::OpenFolder | Action::CloseTab | Action::Save | Action::SaveAs | Action::Palette | Action::ToggleChat | Action::ToggleTheme | Action::Fit => true,
                Action::NextTab => self.tabs.len() > 1,
                _ => false,
            };
        }
        // An assembly has no features of its own: only files, tabs, the view and the assistant apply.
        if let Some(doc) = &self.assembly {
            return match action {
                Action::Undo => doc.can_undo(),
                Action::Save | Action::SaveAs => !doc.assembly.parts.is_empty(),
                Action::ToggleExplode => doc.assembly.parts.len() > 1,
                Action::New | Action::NewProject | Action::NewAssembly | Action::NewDrawing | Action::Open | Action::OpenFolder | Action::CloseTab | Action::ToggleSplit | Action::ToggleSection | Action::Palette | Action::ToggleChat | Action::ToggleTheme | Action::CycleDisplay | Action::Show(_) | Action::Fit | Action::ViewFront | Action::ViewTop | Action::ViewRight | Action::ViewIso => true,
                Action::NextTab => self.tabs.len() > 1,
                _ => false,
            };
        }
        let sketching = self.sketch.is_some();
        let busy = sketching || self.editing.is_some();
        match action {
            Action::New | Action::NewProject | Action::NewAssembly | Action::NewDrawing | Action::Open | Action::OpenFolder | Action::CloseTab => !busy,
            Action::NextTab => !busy && self.tabs.len() > 1,
            Action::ToggleSplit => self.tabs.len() > 1 || self.split,
            Action::ToggleSection => self.section.is_some() || self.last_mesh.is_some(),
            Action::ToggleExplode => false,
            Action::Save | Action::SaveAs => !busy && !self.engine.features().is_empty(),
            Action::ExportStl | Action::ExportStep => !busy && self.has_body(),
            Action::Undo => match &self.sketch {
                Some(s) => s.can_undo(),
                None => self.editing.is_none() && self.engine.can_undo(),
            },
            Action::Redo => match &self.sketch {
                Some(s) => s.can_redo(),
                None => self.editing.is_none() && self.engine.can_redo(),
            },
            Action::Sketch | Action::SketchFront | Action::SketchTop | Action::SketchRight => !busy,
            Action::Fillet | Action::Chamfer | Action::Shell | Action::Hole => !busy && self.has_body(),
            Action::Revolve => !busy && !self.sketch_ids().is_empty(),
            Action::Sweep | Action::Loft => !busy && self.sketch_ids().len() >= 2,
            Action::FeatureLinear | Action::FeatureCircular | Action::FeatureMirror => !busy && self.seed().is_some(),
            Action::Offset => self.sketch.as_ref().is_some_and(|s| s.can_pattern()),
            Action::Extrude => !busy && !self.sketch_ids().is_empty(),
            Action::Cut => !busy && !self.sketch_ids().is_empty() && self.has_body(),
            Action::EditSelected | Action::DeleteSelected | Action::ToggleSuppress => !busy && self.selected.is_some(),
            Action::Tool(_) | Action::FinishSketch | Action::CancelSketch => sketching,
            Action::Mirror => self.sketch.as_ref().is_some_and(|s| s.can_mirror()),
            Action::PatternLinear | Action::PatternCircular => self.sketch.as_ref().is_some_and(|s| s.can_pattern()),
            Action::NormalTo => sketching || self.selected_face.is_some() || self.selected_plane.is_some(),
            Action::ToggleTheme | Action::ToggleChat | Action::CycleDisplay | Action::Show(_) => true,
            Action::Relate(r) => self.sketch.as_ref().is_some_and(|s| s.can_relate(r)),
            Action::Construction => self.sketch.as_ref().is_some_and(|s| s.has_curve_selected()),
            Action::DeleteInSketch => self.sketch.as_ref().is_some_and(|s| !s.selection.is_empty()),
            Action::Palette | Action::Fit | Action::ViewFront | Action::ViewTop | Action::ViewRight | Action::ViewIso | Action::ToggleProjection => true,
        }
    }

    fn run(&mut self, action: Action) {
        if !self.enabled(action) {
            return;
        }
        if !matches!(action, Action::Palette | Action::ToggleChat) {
            self.recent.push(action.info().1.to_string());
            if self.recent.len() > 8 {
                self.recent.remove(0);
            }
        }
        match action {
            Action::New => self.new_tab(),
            Action::NewAssembly => {
                if self.held_here().is_none() {
                    let folder = self.project.clone().or_else(|| self.path.as_ref().and_then(|p| p.parent().map(PathBuf::from))).unwrap_or_default();
                    self.new_tab();
                    self.assembly = Some(crate::assembly_ui::AssemblyDoc::new(folder));
                    self.refresh_mesh();
                } else {
                    self.new_tab(); // says why not
                }
            }
            Action::NewDrawing => {
                if self.held_here().is_none() {
                    // A drawing of what is on screen, if that is saved; else a blank sheet in the project.
                    let shown = self.path.clone().filter(|p| p.is_absolute() && self.drawing.is_none());
                    let folder = shown.as_ref().and_then(|p| p.parent().map(PathBuf::from)).or_else(|| self.project.clone()).unwrap_or_default();
                    let unsaved = self.path.is_none() && (self.assembly.is_some() || !self.engine.features().is_empty());
                    self.new_tab();
                    self.drawing = Some(match &shown {
                        Some(file) => crate::drawing_ui::DrawingDoc::of_file(folder.clone(), &crate::project::relative(&folder, file), &tab_title(&shown)),
                        None => crate::drawing_ui::DrawingDoc::new(folder),
                    });
                    self.modified = shown.is_some();
                    self.refresh_mesh();
                    if unsaved {
                        self.toast(ToastKind::Info, "A blank sheet", Some("Save the part first to get views of it. Views are made from saved files.".into()));
                    }
                } else {
                    self.new_tab(); // says why not
                }
            }
            Action::Save | Action::SaveAs if self.drawing.is_some() => {
                let named = self.drawing.as_ref().map(|d| d.drawing.title.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| "drawing".into());
                let path = match (&self.path, action) {
                    (Some(p), Action::Save) if p.is_absolute() => Some(p.clone()),
                    _ => rfd::FileDialog::new().add_filter("SprockyCAD drawing", &["json"]).set_file_name(format!("{named}.drawing.json")).set_directory(self.drawing.as_ref().map(|d| d.folder.clone()).unwrap_or_default()).save_file(),
                };
                if let (Some(path), Some(doc)) = (path, &mut self.drawing) {
                    match doc.save(&path) {
                        Ok(()) => {
                            let from = self.path.clone();
                            doc.file_renamed(Some(&path), from.as_deref().unwrap_or(&path), &path);
                            self.path = Some(path);
                            self.modified = false;
                            self.project_listed = f64::NEG_INFINITY;
                            self.toast(ToastKind::Good, "Saved", self.path.as_ref().map(|p| p.display().to_string()));
                        }
                        Err(e) => self.toast(ToastKind::Bad, e, None),
                    }
                }
            }
            Action::Undo if self.drawing.is_some() => {
                if self.drawing.as_mut().is_some_and(|doc| doc.undo()) {
                    self.modified = true;
                }
            }
            Action::Fit if self.drawing.is_some() => {
                if let Some(doc) = &mut self.drawing {
                    doc.fit();
                }
            }
            Action::Save | Action::SaveAs if self.assembly.is_some() => {
                let path = match (&self.path, action) {
                    (Some(p), Action::Save) if p.is_absolute() => Some(p.clone()),
                    _ => rfd::FileDialog::new().add_filter("SprockyCAD assembly", &["json"]).set_file_name("assembly.assembly.json").set_directory(self.assembly.as_ref().map(|d| d.folder.clone()).unwrap_or_default()).save_file(),
                };
                if let (Some(path), Some(doc)) = (path, &mut self.assembly) {
                    match doc.save(&path) {
                        Ok(()) => {
                            doc.folder = path.parent().map(PathBuf::from).unwrap_or_default();
                            self.path = Some(path);
                            self.modified = false;
                            self.project_listed = f64::NEG_INFINITY;
                            self.toast(ToastKind::Good, "Saved", self.path.as_ref().map(|p| p.display().to_string()));
                        }
                        Err(e) => self.toast(ToastKind::Bad, e, None),
                    }
                }
            }
            Action::Undo if self.assembly.is_some() => {
                if let Some(doc) = &mut self.assembly {
                    doc.undo();
                }
                self.modified = true;
                self.refresh_mesh();
            }
            Action::Open => {
                let mut dialog = rfd::FileDialog::new().add_filter("SprockyCAD part", &["json"]);
                if let Some(folder) = &self.project {
                    dialog = dialog.set_directory(folder);
                }
                if let Some(path) = dialog.pick_file() {
                    self.open_path(path);
                }
            }
            Action::NewProject => {
                // The name typed in the dialog becomes the project's folder.
                let start = Self::projects_home();
                let _ = std::fs::create_dir_all(&start);
                if let Some(folder) = rfd::FileDialog::new().set_title("New project: choose where it goes and type its name").set_directory(&start).set_file_name("My project").save_file() {
                    match std::fs::create_dir_all(&folder) {
                        Ok(()) => {
                            self.project = Some(folder);
                            self.project_listed = f64::NEG_INFINITY;
                            self.toast(ToastKind::Good, "Project created", Some("Parts, assemblies and the assistant's notes for this design are kept in its folder.".into()));
                        }
                        Err(e) => self.toast(ToastKind::Bad, format!("Could not create the folder: {e}"), None),
                    }
                }
            }
            Action::OpenFolder => {
                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                    self.project = Some(folder);
                    self.project_listed = f64::NEG_INFINITY;
                }
            }
            Action::CloseTab => self.close_tab(self.active_tab()),
            Action::NextTab => self.switch_tab((self.active_tab() + 1) % self.tabs.len()),
            Action::ToggleSplit => self.split = !self.split,
            Action::ToggleExplode => {
                if let Some(doc) = &mut self.assembly {
                    doc.play_explode();
                }
            }
            Action::ToggleSection => {
                self.section = match self.section {
                    Some(_) => None,
                    None => Some(Section { axis: 0, flip: false, at: 0.0 }),
                };
                self.scene_dirty = true;
            }
            Action::Save | Action::SaveAs => {
                let path = match (&self.path, action) {
                    (Some(p), Action::Save) if p.is_absolute() => Some(p.clone()),
                    _ => {
                        let mut dialog = rfd::FileDialog::new().add_filter("SprockyCAD part", &["json"]).set_file_name("part.sprocky.json");
                        if let Some(folder) = &self.project {
                            dialog = dialog.set_directory(folder);
                        }
                        dialog.save_file()
                    }
                };
                if let Some(path) = path {
                    let was_modified = self.modified;
                    if self.exec(Command::Save { path: path.to_string_lossy().into_owned() }) {
                        self.part_saved(&path);
                        self.path = Some(path);
                        self.modified = false;
                        self.project_listed = f64::NEG_INFINITY;
                        self.toast(ToastKind::Good, "Saved", self.path.as_ref().map(|p| p.display().to_string()));
                    } else {
                        self.modified = was_modified;
                    }
                }
            }
            Action::ExportStl | Action::ExportStep => {
                let (format, ext) = if action == Action::ExportStl { (ExportFormat::Stl, "stl") } else { (ExportFormat::Step, "step") };
                if let Some(path) = rfd::FileDialog::new().add_filter(ext, &[ext]).set_file_name(format!("part.{ext}")).save_file() {
                    let was_modified = self.modified;
                    if self.exec(Command::Export { format, path: path.to_string_lossy().into_owned(), tolerance: None }) {
                        self.toast(ToastKind::Good, format!("Exported {}", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()), None);
                    }
                    self.modified = was_modified;
                }
            }
            Action::Undo => match &mut self.sketch {
                Some(s) => s.undo(),
                None => {
                    self.exec(Command::Undo);
                }
            },
            Action::Redo => match &mut self.sketch {
                Some(s) => s.redo(),
                None => {
                    self.exec(Command::Redo);
                }
            },
            Action::Palette => self.palette = Some(Palette { query: String::new(), index: 0, focus: true }),
            Action::Sketch => match (self.selected_face.and_then(|f| self.faces.sketch_plane(f)), self.selected_plane) {
                // A face or plane is already chosen: go straight in. Otherwise ask for one.
                (Some(plane), _) => self.start_sketch(None, plane, SketchGeometry::default()),
                (None, Some(i)) => self.start_sketch(None, origin_planes()[i].0.clone(), SketchGeometry::default()),
                (None, None) => self.plane_pick = !self.plane_pick,
            },
            Action::NormalTo => self.normal_to(),
            // Opens the row of styles; it stays until one is chosen.
            Action::CycleDisplay => self.display_open = !self.display_open,
            Action::ToggleChat => self.chat.toggle(),
            // Asking for the style already showing goes back to the usual one, so W switches wireframe on and off.
            Action::Show(style) => {
                self.display = if self.display == style { Display::ShadedEdges } else { style };
                self.scene_dirty = true;
            }
            Action::Fillet => self.add_blend(true),
            Action::Chamfer => self.add_blend(false),
            Action::Revolve => self.add_revolve(),
            Action::Shell => self.add_shell(),
            Action::Hole => self.add_hole(),
            Action::Sweep => self.add_sweep(),
            Action::Loft => self.add_loft(),
            Action::FeatureLinear | Action::FeatureCircular | Action::FeatureMirror => self.add_repeat(action),
            Action::Offset => {
                if let Some(s) = &mut self.sketch {
                    s.start_pattern(PatternKind::Offset);
                }
            }
            Action::ToggleTheme => {
                theme::set_dark(&self.ctx, !theme::is_dark());
                self.refresh_mesh();
            }
            Action::Mirror => {
                if let Some(s) = &mut self.sketch {
                    s.mirror_selection();
                }
            }
            Action::PatternLinear | Action::PatternCircular => {
                if let Some(s) = &mut self.sketch {
                    s.start_pattern(if action == Action::PatternLinear { PatternKind::Linear } else { PatternKind::Circular });
                }
            }
            Action::SketchFront => self.start_sketch(None, Plane::Xy, SketchGeometry::default()),
            Action::SketchTop => self.start_sketch(None, Plane::Xz, SketchGeometry::default()),
            Action::SketchRight => self.start_sketch(None, Plane::Yz, SketchGeometry::default()),
            Action::Extrude => self.add_extrude(Op::Add),
            Action::Cut => self.add_extrude(Op::Cut),
            Action::EditSelected => self.edit_selected(),
            Action::DeleteSelected => {
                if let Some(id) = self.selected.clone() {
                    if self.exec(Command::Delete { id }) {
                        self.selected = None;
                    }
                }
            }
            Action::ToggleSuppress => {
                if let Some(id) = self.selected.clone() {
                    let suppressed = self.engine.features().iter().find(|f| f.id == id).is_some_and(|f| f.suppressed);
                    self.exec(Command::Suppress { id, suppressed: !suppressed });
                }
            }
            Action::Fit => self.fit(None),
            Action::ViewFront => self.camera.look(Quat::IDENTITY, self.now),
            Action::ViewTop => self.camera.look(Quat::from_rotation_x(-FRAC_PI_2), self.now),
            Action::ViewRight => self.camera.look(Quat::from_rotation_y(FRAC_PI_2), self.now),
            Action::ViewIso => self.camera.look(iso_rotation(), self.now),
            Action::ToggleProjection => {
                self.camera.orthographic = !self.camera.orthographic;
                self.scene_dirty = true;
            }
            Action::Tool(tool) => {
                if let Some(s) = &mut self.sketch {
                    s.set_tool(tool);
                }
            }
            Action::Relate(relation) => {
                if let Some(s) = &mut self.sketch {
                    s.relate(relation);
                }
            }
            Action::Construction => {
                if let Some(s) = &mut self.sketch {
                    s.toggle_construction();
                }
            }
            Action::DeleteInSketch => {
                if let Some(s) = &mut self.sketch {
                    s.delete_selection();
                }
            }
            Action::FinishSketch => self.finish_sketch(),
            Action::CancelSketch => {
                self.sketch = None;
                self.fit(Some(iso_rotation()));
            }
        }
    }

    /// Look straight at the sketch, or at the selected face or plane. Asking
    /// again while already there looks at it from behind instead.
    fn normal_to(&mut self) {
        let plane = match (&self.sketch, self.selected_face, self.selected_plane) {
            (Some(s), _, _) => Some(s.plane.clone()),
            (None, Some(f), _) => self.faces.sketch_plane(f),
            (None, None, Some(i)) => Some(origin_planes()[i].0.clone()),
            _ => None,
        };
        let Some(frame) = plane.and_then(|p| p.frame().ok()) else { return };
        let v = |a: [f64; 3]| Vec3::new(a[0] as f32, a[1] as f32, a[2] as f32);
        let front = Quat::from_mat3(&Mat3::from_cols(v(frame.x), v(frame.y), v(frame.normal)));
        let already = self.camera.rotation.dot(front).abs() > 0.9995;
        self.camera.look(if already { front * Quat::from_rotation_y(std::f32::consts::PI) } else { front }, self.now);
    }

    /// Frame the body (or a default area) in the view.
    fn fit(&mut self, rotation: Option<Quat>) {
        let (center, radius) = match (&self.sketch, self.scene.as_ref().and_then(|s| s.bounds)) {
            (Some(s), _) => s.bounds(),
            (None, Some(b)) => b,
            (None, None) => (Vec3::ZERO, 60.0),
        };
        self.camera.frame(center, radius, rotation, self.now);
    }

    fn start_sketch(&mut self, feature_id: Option<String>, plane: Plane, geometry: SketchGeometry) {
        if self.assembly.is_some() {
            return; // sketches belong to parts
        }
        match SketchSession::new(feature_id, plane, geometry) {
            Ok(mut session) => {
                // The part's edges can be snapped to while sketching.
                session.set_part_edges(&self.edges.all());
                let f = &session.frame;
                let v = |a: [f64; 3]| Vec3::new(a[0] as f32, a[1] as f32, a[2] as f32);
                let rotation = Quat::from_mat3(&Mat3::from_cols(v(f.x), v(f.y), v(f.normal)));
                // A new sketch on a part is framed around the part, since that is what it will be drawn against.
                let (center, radius) = match self.scene.as_ref().and_then(|s| s.bounds).filter(|_| session.is_empty()) {
                    Some(body) => body,
                    None => session.bounds(),
                };
                self.camera.orthographic = true;
                self.camera.frame(center, radius, Some(rotation), self.now);
                self.sketch = Some(session);
                self.selected = None;
                self.selected_face = None;
                self.hover_face = None;
                self.scene_dirty = true;
                self.selected_plane = None;
                self.plane_pick = false;
            }
            Err(message) => self.toast(ToastKind::Bad, "This sketch cannot be opened", Some(message)),
        }
    }

    fn finish_sketch(&mut self) {
        let Some(session) = &self.sketch else { return };
        if session.is_empty() {
            self.sketch = None;
            self.toast(ToastKind::Info, "The sketch was empty, so nothing was added.", None);
            return;
        }
        let id = session.feature_id.clone().unwrap_or_else(|| self.fresh_name("Sketch"));
        let feature = Feature { id: id.clone(), suppressed: false, kind: FeatureKind::Sketch { plane: session.plane.clone(), profiles: vec![], geometry: Some(session.finished_geometry()) } };
        let command = if session.feature_id.is_some() { Command::Update { feature } } else { Command::Add { feature } };
        if self.exec(command) {
            self.sketch = None;
            self.selected = Some(id);
            self.fit(Some(iso_rotation()));
        }
    }

    /// The distance a new extrusion or cut starts with: the last one accepted in this
    /// session, else the newest one in the part, else 10 mm.
    fn default_distance(&self) -> f64 {
        let in_part = self.engine.features().iter().rev().find_map(|f| match &f.kind {
            FeatureKind::Extrude { extent: Extent::Blind { distance } | Extent::Symmetric { distance }, .. } => Some(*distance),
            _ => None,
        });
        self.last_distance.or(in_part).unwrap_or(10.0)
    }

    /// What is selected, in words an agent can act on: "this face" needs a place and a direction.
    fn selection_for_assistant(&self) -> Option<(String, String)> {
        let p = |v: [f64; 3]| format!("[{:.2}, {:.2}, {:.2}]", v[0], v[1], v[2]);
        if !self.selected_edges.is_empty() {
            let points: Vec<String> = self.selected_edges.iter().filter_map(|id| self.edges.point_on(*id)).map(p).collect();
            let label = if points.len() == 1 { "1 edge".to_string() } else { format!("{} edges", points.len()) };
            return Some((label, format!("{} of the body, each given by a point on it: {}", if points.len() == 1 { "an edge" } else { "edges" }, points.join(", "))));
        }
        if let Some(face) = self.selected_face {
            let (at, normal) = (self.faces.point_on(face)?, self.faces.faces.get(face as usize)?.normal);
            return Some(("a face".into(), format!("a face of the body: a point on it is {}, and it faces [{:.2}, {:.2}, {:.2}]", p(at), normal.x, normal.y, normal.z)));
        }
        let id = self.selected.as_ref()?;
        Some((format!("“{id}”"), format!("the feature \"{id}\"")))
    }

    fn add_extrude(&mut self, op: Op) {
        // Use the selected sketch, else the newest one.
        let sketches = self.sketch_ids();
        let Some(sketch) = self.selected.clone().filter(|s| sketches.contains(s)).or_else(|| sketches.last().cloned()) else { return };
        let id = self.fresh_name(if op == Op::Cut { "Cut" } else { "Extrude" });
        let checkpoint = self.engine.checkpoint();
        let volume_before = self.engine.state().body.map(|b| b.volume);
        // A set distance comes first: the last one used in this part, else 10 mm. A cut tries
        // both ways, since only one of them goes into the body.
        let distance = self.default_distance();
        let attempts: Vec<(Extent, bool)> = match op {
            Op::Cut => vec![(Extent::Blind { distance }, false), (Extent::Blind { distance }, true), (Extent::ThroughAll, false), (Extent::ThroughAll, true)],
            _ => vec![(Extent::Blind { distance }, false)],
        };
        let mut last_error = None;
        for (extent, reverse) in attempts {
            let draft = Feature { id: id.clone(), suppressed: false, kind: FeatureKind::Extrude { sketch: sketch.clone(), extent, op, reverse } };
            let response = self.engine.apply(Command::Add { feature: draft.clone() });
            // A cut that goes the wrong way succeeds but removes nothing: try the next way.
            let unchanged = op == Op::Cut && matches!((volume_before, response.state.body.as_ref().map(|b| b.volume)), (Some(a), Some(b)) if (a - b).abs() < 1e-9);
            if response.error.is_none() && unchanged {
                let _ = self.engine.rollback(checkpoint);
                last_error = Some(SprockyError { hint: Some("The sketch may lie outside the body.".into()), ..SprockyError::new("cut_removes_nothing", "This cut does not remove any material.") });
                continue;
            }
            match response.error {
                None => {
                    self.modified = true;
                    self.refresh_mesh();
                    self.selected = Some(id);
                    self.editing = Some(FeatureEdit { draft, pick_face: false, focus: true, checkpoint, error: None });
                    return;
                }
                Some(e) => last_error = Some(e),
            }
        }
        if let Some(e) = last_error {
            self.toast(ToastKind::Bad, e.message, e.hint);
        }
    }

    /// Round or bevel the selected edges, and open the result for editing.
    fn add_blend(&mut self, round: bool) {
        let edges: Vec<[f64; 3]> = self.selected_edges.iter().filter_map(|id| self.edges.point_on(*id)).collect();
        if edges.is_empty() {
            self.toast(ToastKind::Info, "Select the edges first.", Some("Click an edge of the part. Shift-click adds more.".into()));
            return;
        }
        let checkpoint = self.engine.checkpoint();
        let id = self.fresh_name(if round { "Fillet" } else { "Chamfer" });
        let mut last_error = None;
        // Start with a modest size and go smaller if the part is too small for it.
        for size in [2.0, 1.0, 0.5, 0.2] {
            let kind = if round { FeatureKind::Fillet { edges: edges.clone(), radius: size } } else { FeatureKind::Chamfer { edges: edges.clone(), distance: size } };
            let response = self.engine.apply(Command::Add { feature: Feature { id: id.clone(), suppressed: false, kind } });
            match response.error {
                None => {
                    let draft = self.engine.features().last().cloned().expect("just added");
                    self.selected = Some(draft.id.clone());
                    self.modified = true;
                    self.editing = Some(FeatureEdit { draft, pick_face: false, focus: true, checkpoint, error: None });
                    self.refresh_mesh();
                    return;
                }
                Some(e) => last_error = Some(e),
            }
        }
        if let Some(e) = last_error {
            self.toast(ToastKind::Bad, e.message, e.hint);
        }
    }

    /// The selected feature, if it is one that can be patterned or mirrored.
    fn seed(&self) -> Option<&Feature> {
        let id = self.selected.as_ref()?;
        self.engine.features().iter().find(|f| &f.id == id && matches!(f.kind, FeatureKind::Extrude { .. } | FeatureKind::Revolve { .. }))
    }

    /// Repeat the selected extrude or revolve: in a row, around an axis, or mirrored.
    fn add_repeat(&mut self, action: Action) {
        let Some(seed) = self.seed().cloned() else { return };
        // Start from the seed's own sketch plane: along it, around its normal, or mirrored across its side.
        let (FeatureKind::Extrude { sketch, .. } | FeatureKind::Revolve { sketch, .. }) = &seed.kind else { return };
        let frame = self.engine.features().iter().find(|f| &f.id == sketch).and_then(|f| match &f.kind {
            FeatureKind::Sketch { plane, .. } => plane.frame().ok(),
            _ => None,
        });
        let (x, normal) = frame.map_or(([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]), |f| (f.x, f.normal));
        let (base, kind) = match action {
            Action::FeatureLinear => ("Pattern", FeatureKind::LinearPattern { feature: seed.id, direction: x, spacing: 20.0, count: 3 }),
            Action::FeatureCircular => ("Pattern", FeatureKind::CircularPattern { feature: seed.id, origin: [0.0; 3], axis: normal, count: 4, angle: 360.0 }),
            _ => ("Mirror", FeatureKind::Mirror { feature: seed.id, point: [0.0; 3], normal: x }),
        };
        self.add_and_edit(base, kind);
    }

    /// Sweep one sketch along another. The newest two sketches are tried both ways round.
    fn add_sweep(&mut self) {
        let sketches = self.sketch_ids();
        let [.., a, b] = &sketches[..] else { return };
        let checkpoint = self.engine.checkpoint();
        let id = self.fresh_name("Sweep");
        let mut last_error = None;
        for (profile, path) in [(a, b), (b, a)] {
            let kind = FeatureKind::Sweep { profile: profile.clone(), path: path.clone(), op: Op::Add };
            match self.engine.apply(Command::Add { feature: Feature { id: id.clone(), suppressed: false, kind } }).error {
                None => return self.open_new_feature(checkpoint),
                Some(e) => last_error = Some(e),
            }
        }
        if let Some(e) = last_error {
            self.toast(ToastKind::Bad, e.message, Some("A sweep needs two sketches: a closed outline, and a path that starts where the outline is.".into()));
        }
    }

    /// Loft through the sketches that no feature uses yet, in the order they were made.
    fn add_loft(&mut self) {
        let used: Vec<String> = self.engine.features().iter().flat_map(|f| Self::sketches_of(f)).collect();
        let free: Vec<String> = self.sketch_ids().into_iter().filter(|s| !used.contains(s)).collect();
        if free.len() < 2 {
            self.toast(ToastKind::Info, "A loft joins two or more sketches.", Some("Draw the outlines on planes at different heights: set \"Offset from plane\" while sketching.".into()));
            return;
        }
        self.add_and_edit("Loft", FeatureKind::Loft { sketches: free, ruled: false, op: Op::Add });
    }

    /// The sketches a feature is built from, shown under it in the tree.
    fn sketches_of(f: &Feature) -> Vec<String> {
        match &f.kind {
            FeatureKind::Extrude { sketch, .. } | FeatureKind::Revolve { sketch, .. } => vec![sketch.clone()],
            FeatureKind::Sweep { profile, path, .. } => vec![profile.clone(), path.clone()],
            FeatureKind::Loft { sketches, .. } => sketches.clone(),
            _ => vec![],
        }
    }

    /// Turn the selected (or newest) sketch about its centerline.
    fn add_revolve(&mut self) {
        let sketches = self.sketch_ids();
        let Some(sketch) = self.selected.clone().filter(|s| sketches.contains(s)).or_else(|| sketches.last().cloned()) else { return };
        let kind = FeatureKind::Revolve { sketch, axis: None, angle: 360.0, op: Op::Add, reverse: false };
        self.add_and_edit("Revolve", kind);
    }

    /// Hollow the part, opening the selected face.
    fn add_shell(&mut self) {
        let Some(open) = self.selected_face.and_then(|f| self.faces.point_on(f)) else {
            self.toast(ToastKind::Info, "Select the face to open first.", Some("Click a flat face of the part; it becomes the opening.".into()));
            return;
        };
        let checkpoint = self.engine.checkpoint();
        let id = self.fresh_name("Shell");
        let mut last_error = None;
        for thickness in [2.0, 1.0, 0.5] {
            let response = self.engine.apply(Command::Add { feature: Feature { id: id.clone(), suppressed: false, kind: FeatureKind::Shell { thickness, open: vec![open] } } });
            match response.error {
                None => return self.open_new_feature(checkpoint),
                Some(e) => last_error = Some(e),
            }
        }
        if let Some(e) = last_error {
            self.toast(ToastKind::Bad, e.message, e.hint);
        }
    }

    /// Drill into the selected flat face, starting with one hole at its middle.
    fn add_hole(&mut self) {
        let face = self.selected_face.filter(|f| self.faces.faces.get(*f as usize).is_some_and(|face| face.normal != Vec3::ZERO));
        let Some((face, plane)) = face.and_then(|f| Some((f, self.faces.sketch_plane(f)?))) else {
            self.toast(ToastKind::Info, "Select the face to drill into first.", Some("Click a flat face of the part, then Hole.".into()));
            return;
        };
        let Ok(frame) = plane.frame() else { return };
        // The middle of the face, by area.
        let (mut sum, mut total) = (Vec3::ZERO, 0.0f32);
        for (triangle, _) in self.faces.triangles.iter().zip(&self.faces.triangle_face).filter(|(_, f)| **f == face) {
            let area = (triangle[1] - triangle[0]).cross(triangle[2] - triangle[0]).length();
            sum += (triangle[0] + triangle[1] + triangle[2]) / 3.0 * area;
            total += area;
        }
        let middle = sum / total.max(1e-9);
        let along = |axis: [f64; 3]| (0..3).map(|k| (middle[k] as f64 - frame.origin[k]) * axis[k]).sum::<f64>();
        let centre = [(along(frame.x) * 100.0).round() / 100.0, (along(frame.y) * 100.0).round() / 100.0];
        self.add_and_edit("Hole", FeatureKind::Hole { plane, centers: vec![centre], diameter: 5.5, depth: None, counterbore: None, countersink: None, reverse: false });
    }

    /// What the selection measures: the length of an edge, the size of a circle, the
    /// distance and angle between two edges, the area of a face.
    fn measurement(&self) -> Option<String> {
        let mm = |v: f32| crate::sketch_ui::format_value((v as f64 * 100.0).round() / 100.0);
        // An edge as its pieces, its length, and its circle (centre, radius, closed) if it is round.
        let edge = |id: u32| {
            let pieces: Vec<(Vec3, Vec3)> = self.edges.lines(id).collect();
            let length: f32 = pieces.iter().map(|(a, b)| a.distance(*b)).sum();
            let round = (pieces.len() >= 4).then(|| {
                let (a, b, c) = (pieces[0].0, pieces[pieces.len() / 3].1, pieces[2 * pieces.len() / 3].1);
                let (ab, ac) = (b - a, c - a);
                let n = ab.cross(ac);
                let centre = a + (n.cross(ab) * ac.length_squared() + ac.cross(n) * ab.length_squared()) / (2.0 * n.length_squared().max(1e-12));
                let radius = centre.distance(a);
                let fits = pieces.iter().all(|p| (p.1.distance(centre) - radius).abs() < radius * 3e-3 + 1e-4);
                fits.then(|| (centre, radius, pieces[0].0.distance(pieces[pieces.len() - 1].1) < radius * 1e-3 + 1e-4))
            });
            (pieces, length, round.flatten())
        };
        match self.selected_edges.as_slice() {
            [one] => {
                let (pieces, length, round) = edge(*one);
                Some(match round {
                    Some((_, r, true)) => format!("Circle  ⌀ {} mm   R {} mm   around {} mm", mm(2.0 * r), mm(r), mm(std::f32::consts::TAU * r)),
                    Some((_, r, false)) => format!("Arc  R {} mm   length {} mm", mm(r), mm(length)),
                    None if pieces.len() == 1 => format!("Length {} mm", mm(length)),
                    None => format!("Curve length {} mm", mm(length)),
                })
            }
            [first, second] => {
                let (a, _, round_a) = edge(*first);
                let (b, _, round_b) = edge(*second);
                if let (Some((ca, ..)), Some((cb, ..))) = (round_a, round_b) {
                    return Some(format!("Centre to centre {} mm", mm(ca.distance(cb))));
                }
                // The nearest approach, taking each piece's ends against the other's pieces.
                let to_piece = |p: Vec3, (s, e): (Vec3, Vec3)| {
                    let d = e - s;
                    p.distance(s + d * ((p - s).dot(d) / d.length_squared().max(1e-12)).clamp(0.0, 1.0))
                };
                let mut gap = f32::MAX;
                for x in &a {
                    for y in &b {
                        gap = gap.min(to_piece(x.0, *y)).min(to_piece(x.1, *y)).min(to_piece(y.0, *x)).min(to_piece(y.1, *x));
                    }
                }
                if let ([x], [y]) = (a.as_slice(), b.as_slice()) {
                    let (dx, dy) = ((x.1 - x.0).normalize_or_zero(), (y.1 - y.0).normalize_or_zero());
                    let angle = dx.dot(dy).abs().clamp(0.0, 1.0).acos().to_degrees();
                    if angle < 0.01 {
                        // Parallel: how far apart the two lines run.
                        let across = (y.0 - x.0) - dx * (y.0 - x.0).dot(dx);
                        return Some(format!("Parallel, {} mm apart", mm(across.length())));
                    }
                    return Some(format!("Angle {}°   nearest {} mm", mm(angle), mm(gap)));
                }
                Some(format!("Nearest {} mm", mm(gap)))
            }
            [] => {
                let face = self.selected_face?;
                let area: f32 = self.faces.triangles.iter().zip(&self.faces.triangle_face).filter(|(_, f)| **f == face).map(|(t, _)| (t[1] - t[0]).cross(t[2] - t[0]).length() / 2.0).sum();
                Some(format!("Area {} mm²", mm(area)))
            }
            _ => None,
        }
    }

    fn add_and_edit(&mut self, base: &str, kind: FeatureKind) {
        let checkpoint = self.engine.checkpoint();
        let id = self.fresh_name(base);
        let response = self.engine.apply(Command::Add { feature: Feature { id, suppressed: false, kind } });
        match response.error {
            None => self.open_new_feature(checkpoint),
            Some(e) => self.toast(ToastKind::Bad, e.message, e.hint),
        }
    }

    /// Open the feature that was just added, so its values can be set straight away.
    fn open_new_feature(&mut self, checkpoint: usize) {
        let draft = self.engine.features().last().cloned().expect("just added");
        self.selected = Some(draft.id.clone());
        self.modified = true;
        self.editing = Some(FeatureEdit { draft, pick_face: false, focus: true, checkpoint, error: None });
        self.refresh_mesh();
    }

    /// Send the feature being edited to the engine and show the result.
    fn apply_draft(&mut self) {
        let Some(draft) = self.editing.as_ref().map(|e| e.draft.clone()) else { return };
        let response = self.engine.apply(Command::Update { feature: draft });
        if let Some(edit) = &mut self.editing {
            edit.error = response.error;
        }
        if response.ok {
            self.modified = true;
            self.refresh_mesh();
        }
    }

    fn edit_selected(&mut self) {
        let Some(feature) = self.selected.as_ref().and_then(|id| self.engine.features().iter().find(|f| &f.id == id)).cloned() else { return };
        match &feature.kind {
            FeatureKind::Sketch { plane, geometry: Some(geometry), .. } => self.start_sketch(Some(feature.id.clone()), plane.clone(), geometry.clone()),
            FeatureKind::Sketch { .. } => self.toast(ToastKind::Info, "This sketch was written as fixed outlines.", Some("Only sketches drawn in the app, or given as geometry, can be edited here.".into())),
            _ => {
                self.editing = Some(FeatureEdit { draft: feature, pick_face: false, focus: true, checkpoint: self.engine.checkpoint(), error: None });
                self.refresh_mesh();
            }
        }
    }

    fn finish_edit(&mut self, keep: bool) {
        let Some(edit) = self.editing.take() else { return };
        if keep && edit.error.is_none() {
            if let FeatureKind::Extrude { extent: Extent::Blind { distance } | Extent::Symmetric { distance }, .. } = &edit.draft.kind {
                self.last_distance = Some(*distance);
            }
            self.engine.squash_undo(edit.checkpoint);
        } else {
            let _ = self.engine.rollback(edit.checkpoint);
            if !self.engine.features().iter().any(|f| Some(&f.id) == self.selected.as_ref()) {
                self.selected = None;
            }
            self.refresh_mesh();
        }
    }

    // --- frame ----------------------------------------------------------------

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.palette.is_some() {
            return;
        }
        let typing = ctx.egui_wants_keyboard_input();
        let mut fired = None;
        ctx.input_mut(|i| {
            // Longer chords first, so Shift+Cmd+Z is not taken for Cmd+Z.
            let mut actions: Vec<(Action, KeyboardShortcut)> = ALL_ACTIONS.iter().chain([Action::Palette, Action::DeleteInSketch].iter()).filter_map(|a| a.shortcut().map(|s| (*a, s))).collect();
            actions.sort_by_key(|(_, s)| std::cmp::Reverse(s.modifiers.shift as u8 + s.modifiers.command as u8));
            for (action, shortcut) in actions {
                let plain = shortcut.modifiers == Modifiers::NONE;
                if plain && (typing || i.modifiers.any()) {
                    continue;
                }
                if !self.enabled(action) {
                    continue;
                }
                if i.consume_shortcut(&shortcut) {
                    fired = Some(action);
                    break;
                }
            }
            if fired.is_none() && !typing && i.key_pressed(Key::Backspace) {
                fired = Some(if self.sketch.is_some() { Action::DeleteInSketch } else { Action::DeleteSelected });
            }
        });
        if let Some(action) = fired {
            self.run(action);
        }
        let escape = ctx.input(|i| i.key_pressed(Key::Escape));
        let enter = !typing && ctx.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.any());
        if escape {
            if let Some(s) = &mut self.sketch {
                s.escape();
            } else if self.editing.is_some() {
                self.finish_edit(false);
            } else if self.plane_pick {
                self.plane_pick = false;
            } else {
                if let Some(doc) = &mut self.assembly {
                    doc.clear_picks();
                }
                self.selected = None;
                self.selected_plane = None;
                self.selected_face = None;
                self.selected_edges.clear();
                self.scene_dirty = true;
            }
        }
        if enter && self.editing.is_some() {
            self.finish_edit(true);
        }
    }

    /// One command as a toolbar button. `name` is the short label under the icon.
    fn bar_action(&mut self, ui: &mut egui::Ui, action: Action, name: &str, labels: bool, active: bool, tint: Option<Color32>) {
        let (glyph, full) = action.info();
        let tip = match action.shortcut() {
            Some(s) => format!("{full}  ({})", ui.ctx().format_shortcut(&s)),
            None => full.to_string(),
        };
        if bar_button(ui, glyph, labels.then_some(name), active, self.enabled(action), tint).on_hover_text(tip).clicked() {
            self.pending.push(action);
        }
    }

    /// The small arrow beside a toolbar button, holding its variants.
    fn bar_more(&mut self, ui: &mut egui::Ui, what: &str, actions: &[Action]) {
        ui.add_space(-2.0);
        ui.scope(|ui| {
            let visuals = ui.visuals_mut();
            visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
            visuals.widgets.inactive.bg_stroke = Stroke::NONE;
            visuals.widgets.hovered.bg_stroke = Stroke::NONE;
            visuals.widgets.open.bg_stroke = Stroke::NONE;
            ui.spacing_mut().button_padding = egui::vec2(2.0, 14.0);
            ui.menu_button(RichText::new(icon::CARET_DOWN).size(9.0).color(theme::muted()), |ui| {
                ui.set_min_width(210.0);
                for action in actions {
                    self.menu_item(ui, *action);
                }
            })
            .response
            .on_hover_text(format!("More {what} tools"));
        });
    }

    fn menu_item(&mut self, ui: &mut egui::Ui, action: Action) {
        let (glyph, name) = action.info();
        let mut button = egui::Button::new(format!("{glyph}  {name}"));
        if let Some(s) = action.shortcut() {
            button = button.shortcut_text(ui.ctx().format_shortcut(&s));
        }
        if ui.add_enabled(self.enabled(action), button).clicked() {
            self.pending.push(action);
            ui.close();
        }
    }

    /// Keep the bar on tools that suit what is on screen: an assembly's when an assembly is opened,
    /// the sketch tools while sketching.
    fn settle_ribbon(&mut self) {
        // A drawing counts as its own kind of document, told apart from an assembly by the sketch flag it never has.
        let sheet = self.drawing.is_some();
        let now = (self.assembly.is_some() || sheet, self.sketch.is_some());
        let seen = std::mem::replace(&mut self.ribbon_seen, now);
        if sheet {
            if !Ribbon::for_document(false, true).contains(&self.ribbon) {
                // An empty sheet is for drawing on; one with views opens on them.
                self.ribbon = if self.drawing.as_ref().is_some_and(|d| d.drawing.views.is_empty() && !d.drawing.draft.is_empty()) { Ribbon::Draft } else { Ribbon::Drawing };
            }
            return;
        }
        if now.0 != seen.0 {
            self.ribbon = if now.0 { Ribbon::Assembly } else if now.1 { Ribbon::Sketch } else { Ribbon::Solid };
        } else if now.1 && !seen.1 {
            self.ribbon = Ribbon::Sketch;
        } else if !now.1 && seen.1 && self.ribbon == Ribbon::Sketch {
            self.ribbon = Ribbon::Solid;
        }
        if !Ribbon::for_document(now.0, false).contains(&self.ribbon) {
            self.ribbon = Ribbon::for_document(now.0, false)[0];
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        self.settle_ribbon();
        ui.spacing_mut().item_spacing.y = 0.0;
        let width = ui.available_width();
        // First row: the menu, the document's name, the tabs of tools, and what is always at hand.
        ui.allocate_ui_with_layout(egui::vec2(width, 28.0), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.scope(|ui| {
                ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
                ui.menu_button(RichText::new(icon::LIST).size(17.0), |ui| {
                    ui.set_min_width(230.0);
                    for a in [Action::New, Action::Open, Action::Save, Action::SaveAs] {
                        self.menu_item(ui, a);
                    }
                    ui.separator();
                    for a in [Action::ExportStl, Action::ExportStep] {
                        self.menu_item(ui, a);
                    }
                    ui.separator();
                    self.menu_item(ui, Action::ToggleTheme);
                })
                .response
                .on_hover_text("Menu");
            });
            ui.add_space(4.0);
            ui.label(RichText::new(self.title()).color(theme::muted()));
            ui.add_space(14.0);
            for tab in Ribbon::for_document(self.assembly.is_some(), self.drawing.is_some()) {
                let active = self.ribbon == *tab;
                let text = egui::WidgetText::from(RichText::new(tab.name()).size(13.0)).into_galley(ui, None, f32::INFINITY, egui::TextStyle::Button);
                let (rect, response) = ui.allocate_exact_size(egui::vec2(text.size().x + 22.0, 28.0), Sense::click());
                let ink = if active { theme::text() } else if response.hovered() { theme::text() } else { theme::muted() };
                if response.hovered() && !active {
                    ui.painter().rect_filled(rect.shrink2(egui::vec2(1.0, 3.0)), theme::RADIUS, theme::hover());
                }
                ui.painter().galley(rect.center() - text.size() / 2.0, text, ink);
                if active {
                    ui.painter().hline((rect.left() + 8.0)..=(rect.right() - 8.0), rect.bottom() - 1.0, Stroke::new(2.0, theme::accent()));
                }
                if response.on_hover_text(tab.about()).clicked() {
                    self.ribbon = *tab;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let small = |ui: &mut egui::Ui, glyph: &str, active: bool, enabled: bool, tint: Color32| {
                    let (rect, response) = ui.allocate_exact_size(egui::vec2(30.0, 26.0), if enabled { Sense::click() } else { Sense::hover() });
                    if active {
                        ui.painter().rect_filled(rect, theme::RADIUS, theme::accent_wash());
                    } else if enabled && response.hovered() {
                        ui.painter().rect_filled(rect, theme::RADIUS, theme::hover());
                    }
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(17.0), if !enabled { theme::faint() } else if active { theme::accent() } else { tint });
                    response
                };
                let shortcut = |ui: &egui::Ui, action: Action| ui.ctx().format_shortcut(&action.shortcut().expect("has a shortcut"));
                if small(ui, icon::MAGNIFYING_GLASS, false, true, theme::muted()).on_hover_text(format!("Search commands  ({})", shortcut(ui, Action::Palette))).clicked() {
                    self.pending.push(Action::Palette);
                }
                let tint = if self.chat.reviewing() { theme::accent() } else { theme::muted() };
                if small(ui, icon::SPARKLE, self.chat.open, true, tint).on_hover_text(format!("Assistant: describe a part or a change  ({})", shortcut(ui, Action::ToggleChat))).clicked() {
                    self.pending.push(Action::ToggleChat);
                }
                for action in [Action::Redo, Action::Undo] {
                    let (glyph, name) = action.info();
                    if small(ui, glyph, false, self.enabled(action), theme::text()).on_hover_text(format!("{name}  ({})", shortcut(ui, action))).clicked() {
                        self.pending.push(action);
                    }
                }
            });
        });
        // Second row: the tools of the tab.
        ui.allocate_ui_with_layout(egui::vec2(width, theme::TOP_BAR - 28.0), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.add_space(2.0);
            match self.ribbon {
                Ribbon::Solid => self.solid_tools(ui),
                Ribbon::Sketch => self.sketch_tools(ui),
                Ribbon::View => self.view_tools(ui),
                Ribbon::Drawing | Ribbon::Draft => {
                    let draft = self.ribbon == Ribbon::Draft;
                    if let Some(doc) = &mut self.drawing {
                        // The parts and assemblies a view can be made of: the project's, named from the drawing's folder.
                        let files: Vec<String> = self.project.iter().chain(std::iter::once(&doc.folder)).next().map(|f| crate::project::files(f)).unwrap_or_default().iter().filter(|f| !f.to_string_lossy().ends_with(".drawing.json")).map(|f| crate::project::relative(&doc.folder, f)).collect();
                        if if draft { doc.ribbon_draft(ui) } else { doc.ribbon_drawing(ui, &files) } {
                            self.modified = true;
                        }
                    }
                }
                Ribbon::Assembly | Ribbon::Motion => {
                    let motion = self.ribbon == Ribbon::Motion;
                    if let Some(doc) = &mut self.assembly {
                        self.ribbon_changed |= if motion { doc.ribbon_motion(ui) } else { doc.ribbon_assemble(ui) };
                    }
                }
            }
        });
    }

    fn solid_tools(&mut self, ui: &mut egui::Ui) {
        self.bar_action(ui, Action::Sketch, "Sketch", true, self.plane_pick, None);
        bar_rule(ui);
        self.bar_action(ui, Action::Extrude, "Extrude", true, false, None);
        self.bar_action(ui, Action::Cut, "Cut", true, false, None);
        self.bar_action(ui, Action::Revolve, "Revolve", true, false, None);
        self.bar_action(ui, Action::Sweep, "Sweep", true, false, None);
        self.bar_action(ui, Action::Loft, "Loft", true, false, None);
        bar_rule(ui);
        self.bar_action(ui, Action::Fillet, "Fillet", true, false, None);
        self.bar_action(ui, Action::Chamfer, "Chamfer", true, false, None);
        self.bar_action(ui, Action::Shell, "Shell", true, false, None);
        self.bar_action(ui, Action::Hole, "Hole", true, false, None);
        bar_rule(ui);
        self.bar_action(ui, Action::FeatureLinear, "Pattern", true, false, None);
        self.bar_more(ui, "pattern", &[Action::FeatureLinear, Action::FeatureCircular]);
        self.bar_action(ui, Action::FeatureMirror, "Mirror", true, false, None);
    }

    /// The sketch tools. Outside a sketch they wait, greyed, behind the button that starts one.
    fn sketch_tools(&mut self, ui: &mut egui::Ui) {
        let tool = self.sketch.as_ref().map(|s| s.tool);
        // Names fit on a normal window; on a narrow one the icons carry it.
        let labels = ui.available_width() > 1200.0;
        if tool.is_some() {
            self.bar_action(ui, Action::FinishSketch, "Finish", labels, false, Some(theme::good()));
            self.bar_action(ui, Action::CancelSketch, "Cancel", labels, false, Some(theme::bad()));
        } else {
            self.bar_action(ui, Action::Sketch, "New sketch", true, self.plane_pick, None);
        }
        bar_rule(ui);
        for (i, (name, tools)) in TOOL_GROUPS.iter().enumerate() {
            if let Some(tool) = tool.filter(|t| tools.contains(t)) {
                self.group_choice[i] = tool;
            }
            let shown = self.group_choice[i];
            self.bar_action(ui, Action::Tool(shown), name, labels, tool == Some(shown), None);
            if tools.len() > 1 {
                let variants: Vec<Action> = tools.iter().map(|t| Action::Tool(*t)).collect();
                self.bar_more(ui, &name.to_lowercase(), &variants);
            }
            if i == 0 {
                bar_rule(ui);
            }
        }
        bar_rule(ui);
        if let Some(tool) = tool.filter(|t| matches!(t, Tool::Fillet | Tool::Chamfer)) {
            self.corner_choice = tool;
        }
        let corner = self.corner_choice;
        self.bar_action(ui, Action::Tool(corner), if corner == Tool::Fillet { "Fillet" } else { "Chamfer" }, labels, tool == Some(corner), None);
        self.bar_more(ui, "corner", &[Action::Tool(Tool::Fillet), Action::Tool(Tool::Chamfer)]);
        self.bar_action(ui, Action::Tool(Tool::Trim), "Trim", labels, tool == Some(Tool::Trim), None);
        let offsetting = self.sketch.as_ref().and_then(|s| s.pattern.as_ref()).is_some_and(|p| p.kind == PatternKind::Offset);
        self.bar_action(ui, Action::Offset, "Offset", labels, offsetting, None);
        self.bar_action(ui, Action::Mirror, "Mirror", labels, false, None);
        let circular = self.sketch.as_ref().and_then(|s| s.pattern.as_ref()).is_some_and(|p| p.kind == PatternKind::Circular);
        let patterning = self.sketch.as_ref().is_some_and(|s| s.pattern.is_some()) && !offsetting;
        self.bar_action(ui, if circular { Action::PatternCircular } else { Action::PatternLinear }, "Pattern", labels, patterning, None);
        self.bar_more(ui, "pattern", &[Action::PatternLinear, Action::PatternCircular]);
        bar_rule(ui);
        self.bar_action(ui, Action::Tool(Tool::Dimension), "Dimension", labels, tool == Some(Tool::Dimension), None);
    }

    /// How the model is looked at: from where, drawn how, cut open or pulled apart.
    fn view_tools(&mut self, ui: &mut egui::Ui) {
        self.bar_action(ui, Action::Fit, "Fit", true, false, None);
        self.bar_action(ui, Action::ViewIso, "Isometric", true, false, None);
        self.bar_action(ui, Action::ViewFront, "Front", true, false, None);
        self.bar_action(ui, Action::ViewTop, "Top", true, false, None);
        self.bar_action(ui, Action::ViewRight, "Right", true, false, None);
        self.bar_action(ui, Action::NormalTo, "Normal to", true, false, None);
        bar_rule(ui);
        for (style, name) in [(Display::ShadedEdges, "Edges"), (Display::Shaded, "Shaded"), (Display::HiddenRemoved, "Hidden"), (Display::Wireframe, "Wireframe")] {
            self.bar_action(ui, Action::Show(style), name, true, self.display == style, None);
        }
        bar_rule(ui);
        self.bar_action(ui, Action::ToggleSection, "Section", true, self.section.is_some(), None);
        self.bar_action(ui, Action::ToggleProjection, "Perspective", true, !self.camera.orthographic, None);
        if self.assembly.is_some() {
            let apart = self.assembly.as_ref().is_some_and(|d| d.explode > 0.0);
            self.bar_action(ui, Action::ToggleExplode, "Explode", true, apart, None);
        }
        bar_rule(ui);
        self.bar_action(ui, Action::ToggleSplit, "Side by side", true, self.split, None);
    }

    /// One line of the tree. Returns the row's response and whether its arrow was clicked.
    #[allow(clippy::too_many_arguments)]
    fn tree_row(ui: &mut egui::Ui, depth: usize, open: Option<bool>, glyph: &str, name: &str, fill: Option<Color32>, dimmed: bool, interactive: bool) -> (egui::Response, bool) {
        let (row, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), theme::ROW), if interactive { Sense::click() } else { Sense::hover() });
        let inner = row.shrink2(egui::vec2(4.0, 0.5));
        if let Some(fill) = fill {
            ui.painter().rect_filled(inner, theme::RADIUS, fill);
        } else if interactive && response.hovered() {
            ui.painter().rect_filled(inner, theme::RADIUS, theme::hover());
        }
        let x = inner.left() + 6.0 + depth as f32 * 16.0;
        let y = inner.center().y;
        let arrow = Rect::from_center_size(Pos2::new(x + 6.0, y), egui::vec2(16.0, theme::ROW));
        if let Some(open) = open {
            ui.painter().text(arrow.center(), Align2::CENTER_CENTER, if open { icon::CARET_DOWN } else { icon::CARET_RIGHT }, FontId::proportional(10.0), theme::muted());
        }
        let ink = if dimmed { theme::faint() } else { theme::text() };
        ui.painter().text(Pos2::new(x + 18.0, y), Align2::LEFT_CENTER, glyph, FontId::proportional(15.0), if dimmed { theme::faint() } else { theme::muted() });
        ui.painter().text(Pos2::new(x + 40.0, y), Align2::LEFT_CENTER, name, FontId::proportional(13.0), ink);
        let on_arrow = open.is_some() && response.clicked() && response.interact_pointer_pos().is_some_and(|p| arrow.contains(p));
        (response, on_arrow)
    }

    /// The left panel: the origin planes, then the features in the order they
    /// were built. A feature holds the sketch it was made from; open it with
    /// its arrow to reach the sketch.
    fn feature_tree(&mut self, ui: &mut egui::Ui) {
        self.project_list(ui);
        let from_bar = std::mem::take(&mut self.ribbon_changed);
        if let Some(doc) = &mut self.drawing {
            if egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| doc.panel(ui)).inner {
                self.modified = true;
            }
            return;
        }
        if let Some(doc) = &mut self.assembly {
            let parts = doc.assembly.parts.len();
            // The lists of parts and mates can outgrow the window.
            let drawn = egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| doc.ui(ui)).inner | from_bar;
            // What plays (the mechanism, the exploded view) moves on with the clock.
            let moved = doc.tick(ui.input(|i| i.stable_dt));
            let playing = doc.animating();
            if playing {
                ui.ctx().request_repaint();
            }
            if moved && !drawn {
                self.pose_assembly();
            } else if self.pose_stale && !playing && !ui.input(|i| i.pointer.any_down()) {
                // It has come to rest: make its faces and edges pickable where they now are.
                self.refresh_mesh();
            }
            if drawn {
                self.modified = true;
                let grew = self.assembly.as_ref().is_some_and(|d| d.assembly.parts.len() != parts);
                self.refresh_mesh();
                if grew {
                    self.fit(Some(iso_rotation()));
                }
            }
            return;
        }
        let locked = self.sketch.is_some() || self.editing.is_some();
        ui.add_space(8.0);
        self.tree_hover_plane = None;
        let sketch_plane = self.sketch.as_ref().map(|s| s.plane.clone());
        for (i, (plane, name, sketch_on)) in origin_planes().into_iter().enumerate() {
            let fill = if self.selected_plane == Some(i) {
                Some(theme::accent_wash())
            } else if sketch_plane.as_ref() == Some(&plane) {
                Some(theme::accent_wash())
            } else {
                None
            };
            let (response, _) = Self::tree_row(ui, 0, None, icon::PARALLELOGRAM, &format!("{name} plane"), fill, false, !locked);
            if response.hovered() && !locked {
                self.tree_hover_plane = Some(i);
            }
            if response.double_clicked() {
                self.pending.push(sketch_on);
            } else if response.clicked() {
                self.selected_plane = if self.selected_plane == Some(i) { None } else { Some(i) };
                self.selected = None;
                self.selected_face = None;
                self.scene_dirty = true;
            }
            response.on_hover_text("Click to select, double-click to sketch on it").context_menu(|ui| {
                ui.set_min_width(200.0);
                self.menu_item(ui, sketch_on);
            });
        }
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(2.0);

        let features: Vec<Feature> = self.engine.features().to_vec();
        let absorbed: Vec<String> = features.iter().flat_map(Self::sketches_of).collect();
        let editing_id = self.editing.as_ref().map(|e| e.draft.id.clone()).or_else(|| self.sketch.as_ref().and_then(|s| s.feature_id.clone()));
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if features.is_empty() {
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.label(RichText::new("Features appear here as you build.").color(theme::faint()).size(12.0));
                });
            }
            // (feature, depth, whether it has a child, shown open)
            let mut rows: Vec<(&Feature, usize, Option<bool>)> = Vec::new();
            for feature in features.iter().filter(|f| !absorbed.contains(&f.id)) {
                let children: Vec<&Feature> = Self::sketches_of(feature).iter().filter_map(|id| features.iter().find(|f| &f.id == id)).collect();
                // A feature opens by itself while its sketch is being edited or is selected.
                let open = (!children.is_empty()).then(|| self.expanded.contains(&feature.id) || children.iter().any(|c| editing_id.as_deref() == Some(c.id.as_str()) || self.selected.as_deref() == Some(c.id.as_str())));
                rows.push((feature, 0, open));
if open == Some(true) {
                    rows.extend(children.into_iter().map(|c| (c, 1, None)));
                }
            }
            for (feature, depth, open) in rows {
                let glyph = match &feature.kind {
                    FeatureKind::Sketch { .. } => icon::PENCIL_SIMPLE,
                    FeatureKind::Extrude { op: Op::Cut, .. } => icon::SUBTRACT,
                    FeatureKind::Extrude { op: Op::Intersect, .. } => icon::INTERSECT,
                    FeatureKind::Extrude { .. } => icon::ARROW_FAT_LINE_UP,
                    FeatureKind::Fillet { .. } => icon::ARROW_ELBOW_DOWN_RIGHT,
                    FeatureKind::Chamfer { .. } => icon::POLYGON,
                    FeatureKind::Revolve { .. } => icon::ARROWS_CLOCKWISE,
                    FeatureKind::Shell { .. } => icon::BOUNDING_BOX,
                    FeatureKind::Hole { .. } => icon::CROSSHAIR,
                    FeatureKind::LinearPattern { .. } => icon::DOTS_THREE,
                    FeatureKind::CircularPattern { .. } => icon::CIRCLES_THREE,
                    FeatureKind::Mirror { .. } => icon::FLIP_HORIZONTAL,
                    FeatureKind::Sweep { .. } => icon::WAVE_SINE,
                    FeatureKind::Loft { .. } => icon::STACK,
                };
                let fill = if editing_id.as_deref() == Some(feature.id.as_str()) {
                    Some(theme::accent_wash())
                } else if self.selected.as_deref() == Some(feature.id.as_str()) {
                    Some(theme::accent_wash().gamma_multiply(0.75))
                } else {
                    None
                };
                let (response, on_arrow) = Self::tree_row(ui, depth, open, glyph, &feature.id, fill, feature.suppressed, !locked);
                // Made or changed by the assistant and not yet kept: marked until the person decides.
                if self.chat.under_review(&feature.id) {
                    ui.painter().text(response.rect.right_center() - egui::vec2(12.0, 0.0), Align2::CENTER_CENTER, icon::SPARKLE, FontId::proportional(12.0), theme::accent());
                }
                if feature.suppressed {
                    ui.painter().text(response.rect.right_center() - egui::vec2(12.0, 0.0), Align2::RIGHT_CENTER, icon::EYE_SLASH, FontId::proportional(13.0), theme::faint());
                }
                if on_arrow {
                    if !self.expanded.remove(&feature.id) {
                        self.expanded.insert(feature.id.clone());
                    } else if self.selected.as_ref().is_some_and(|s| Self::sketches_of(feature).contains(s)) {
                        self.selected = Some(feature.id.clone()); // closing it puts the selection back on the feature
                    }
                } else if response.double_clicked() {
                    self.selected = Some(feature.id.clone());
                    self.pending.push(Action::EditSelected);
                } else if response.clicked() {
                    self.selected = Some(feature.id.clone());
                    self.selected_plane = None;
                    self.selected_face = None;
                    self.scene_dirty = true;
                }
                response.context_menu(|ui| {
                    self.selected = Some(feature.id.clone());
                    ui.set_min_width(200.0);
                    for a in [Action::EditSelected, Action::ToggleSuppress, Action::DeleteSelected] {
                        self.menu_item(ui, a);
                    }
                });
            }
        });
    }

    /// A group in the side panel: a hairline, then its name.
    fn section(ui: &mut egui::Ui, title: &str) {
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(2.0);
        ui.label(RichText::new(title).size(12.0).strong());
        ui.add_space(2.0);
    }

    /// The top of the side panel: what is being edited, with accept and cancel
    /// always in the same place. Returns `Some(true)` for accept.
    fn inspector_header(ui: &mut egui::Ui, glyph: &str, title: &str, subtitle: &str, can_accept: bool, accept_tip: &str, cancel_tip: &str) -> Option<bool> {
        let mut decision = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new(glyph).size(17.0).color(theme::accent()));
            ui.label(RichText::new(title).size(14.5).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let cancel = egui::Button::new(RichText::new(icon::X).size(15.0).color(theme::bad())).min_size(egui::vec2(30.0, theme::HIT));
                if ui.add(cancel).on_hover_text(cancel_tip).clicked() {
                    decision = Some(false);
                }
                let accept = egui::Button::new(RichText::new(icon::CHECK).size(15.0).color(theme::on_accent())).fill(theme::good()).stroke(Stroke::NONE).min_size(egui::vec2(36.0, theme::HIT));
                if ui.add_enabled(can_accept, accept).on_hover_text(accept_tip).clicked() {
                    decision = Some(true);
                }
            });
        });
        ui.label(RichText::new(subtitle).size(12.0).color(theme::muted()));
        decision
    }

    fn sketch_inspector(&mut self, ui: &mut egui::Ui) {
        let Some(session) = &self.sketch else { return };
        let (status, color) = session.status_text();
        let count = session.selection.len();
        let place = match session.plane {
            Plane::Xy => "Front plane",
            Plane::Xz => "Top plane",
            Plane::Yz => "Right plane",
            Plane::Offset { .. } => "Offset plane",
            Plane::Custom { .. } => "On a face",
        };
        let title = session.feature_id.clone().unwrap_or_else(|| "New sketch".into());
        let finish_tip = format!("Finish the sketch  ({})", ui.ctx().format_shortcut(&Action::FinishSketch.shortcut().expect("has a shortcut")));
        match Self::inspector_header(ui, icon::PENCIL_SIMPLE, &title, place, true, &finish_tip, "Leave without keeping the changes") {
            Some(true) => self.pending.push(Action::FinishSketch),
            Some(false) => self.pending.push(Action::CancelSketch),
            None => {}
        }
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 16.0), Sense::hover());
            ui.painter().circle_filled(dot.center(), 4.0, color);
            ui.label(RichText::new(status).color(color));
        })
        .response
        .on_hover_text("Blue geometry can still move. Black is pinned down by relations and dimensions.");
        if let Some(session) = &mut self.sketch {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Offset from plane").color(theme::muted())).on_hover_text("Moves the whole sketch off the plane or face it was started on, along its normal.");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut offset = session.offset;
                    let field = egui::DragValue::new(&mut offset).speed(0.25).custom_formatter(|v, _| crate::sketch_ui::format_value(v)).custom_parser(crate::sketch_ui::parse_value).suffix(" mm").update_while_editing(false);
                    if ui.add(field.min_size(egui::vec2(96.0, theme::HIT))).changed() {
                        session.set_offset(offset);
                        self.scene_dirty = true;
                    }
                });
            });
        }

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if let Some(session) = self.sketch.as_mut().filter(|s| s.pattern.is_some() || matches!(s.tool, Tool::Polygon | Tool::Fillet | Tool::Chamfer)) {
                ui.add_space(6.0);
                ui.separator();
                session.options_panel(ui);
            }

            Self::section(ui, "Add relation");
            ui.label(RichText::new(if count == 0 { "Select lines, circles or points to relate them.".to_string() } else { format!("{count} selected") }).size(12.0).color(theme::muted()));
            ui.add_space(2.0);
            egui::Grid::new("relations").num_columns(3).spacing([4.0, 4.0]).show(ui, |ui| {
                for (i, relation) in RELATIONS.iter().enumerate() {
                    let action = Action::Relate(*relation);
                    let (_, name) = action.info();
                    let width = (theme::INSPECTOR - 24.0 - 8.0) / 3.0 - 2.0;
                    let tip = match action.shortcut() {
                        Some(s) => format!("{name}  ({})", ui.ctx().format_shortcut(&s)),
                        None => name.to_string(),
                    };
                    let short = if *relation == Relation::Perpendicular { "Perpend." } else { name };
                    if ui.add_enabled(self.enabled(action), egui::Button::new(RichText::new(short).size(12.0)).min_size(egui::vec2(width, theme::HIT - 2.0))).on_hover_text(tip).clicked() {
                        self.pending.push(action);
                    }
                    if i % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for action in [Action::Construction, Action::DeleteInSketch] {
                    let (glyph, name) = action.info();
                    if ui.add_enabled(self.enabled(action), egui::Button::new(RichText::new(format!("{glyph}  {}", if action == Action::Construction { "Construction" } else { "Delete" })).size(12.0))).on_hover_text(name).clicked() {
                        self.pending.push(action);
                    }
                }
            });

            if let Some(session) = &mut self.sketch {
                session.constraints_panel(ui);
            }
            ui.add_space(12.0);
        });
    }

    fn feature_inspector(&mut self, ui: &mut egui::Ui) {
        if self.editing.as_ref().is_some_and(|e| !matches!(e.draft.kind, FeatureKind::Extrude { .. })) {
            return self.blend_inspector(ui);
        }
        let sketches = self.sketch_ids();
        let Some(edit) = &mut self.editing else { return };
        let before = edit.draft.clone();
        let FeatureKind::Extrude { sketch, extent, op, reverse } = &mut edit.draft.kind else { return };
        let glyph = if *op == Op::Cut { icon::SUBTRACT } else { icon::ARROW_FAT_LINE_UP };
        let what = match op {
            Op::Add => "Extrude: adds material",
            Op::Cut => "Extrude: removes material",
            Op::Intersect => "Extrude: keeps what overlaps",
        };
        let mut decision = Self::inspector_header(ui, glyph, &edit.draft.id, what, edit.error.is_none(), "Keep the changes  (Enter)", "Discard the changes  (Esc)");

        Self::section(ui, "From");
        egui::ComboBox::from_id_salt("sketch").width(ui.available_width()).selected_text(sketch.clone()).show_ui(ui, |ui| {
            for s in &sketches {
                ui.selectable_value(sketch, s.clone(), s);
            }
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let width = (ui.available_width() - 8.0) / 3.0;
            for (value, name) in [(Op::Add, "Add"), (Op::Cut, "Cut"), (Op::Intersect, "Intersect")] {
                if ui.add(egui::Button::new(name).selected(*op == value).min_size(egui::vec2(width, theme::HIT))).clicked() {
                    *op = value;
                }
            }
        });

        Self::section(ui, "Direction");
        let kind = |e: &Extent| match e {
            Extent::Blind { .. } => 0,
            Extent::Symmetric { .. } => 1,
            Extent::ThroughAll => 2,
            Extent::ThroughAllBoth => 3,
            Extent::UpTo { .. } => 4,
        };
        let names = ["Blind", "Mid plane", "Through all", "Through all, both sides", "Up to face"];
        let mut choice = if edit.pick_face { 4 } else { kind(extent) };
        let shown = choice;
        let distance = match extent {
            Extent::Blind { distance } | Extent::Symmetric { distance } => *distance,
            _ => 10.0,
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let flip = egui::Button::new(RichText::new(icon::ARROWS_DOWN_UP).size(15.0)).selected(*reverse).min_size(egui::vec2(30.0, theme::HIT));
            if ui.add(flip).on_hover_text("Flip the direction").clicked() {
                *reverse = !*reverse;
            }
            egui::ComboBox::from_id_salt("extent").width(ui.available_width()).selected_text(names[choice]).show_ui(ui, |ui| {
                for (i, name) in names.iter().enumerate() {
                    ui.selectable_value(&mut choice, i, *name);
                }
            });
        });
        if choice != shown {
            // "Up to face" changes nothing until a face is clicked.
            edit.pick_face = choice == 4;
            match choice {
                0 => *extent = Extent::Blind { distance },
                1 => *extent = Extent::Symmetric { distance },
                2 => *extent = Extent::ThroughAll,
                3 => *extent = Extent::ThroughAllBoth,
                _ => {}
            }
            edit.focus = true;
        }
        if choice == 4 {
            ui.add_space(2.0);
            if edit.pick_face {
                ui.label(RichText::new(format!("{}  Click a flat face in the view to stop at.", icon::CURSOR)).color(theme::accent()));
            } else if ui.button("Pick another face").clicked() {
                edit.pick_face = true;
            }
        }
        if let Extent::Blind { distance } | Extent::Symmetric { distance } = extent {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Distance").color(theme::muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let field = ui.add(
                        egui::DragValue::new(distance)
                            .speed(0.25)
                            .range(0.001..=100_000.0)
                            .custom_formatter(|v, _| crate::sketch_ui::format_value(v))
                            .custom_parser(crate::sketch_ui::parse_value)
                            .suffix(" mm")
                            .update_while_editing(false)
                            .min_size(egui::vec2(120.0, theme::HIT)),
                    );
                    // The distance is what you came here to type: the keyboard goes there first.
                    // It starts with the whole value selected, so typing replaces it.
                    if edit.focus {
                        field.request_focus();
                        // A window in the background cannot take the keyboard: wait for it without redrawing.
                        if ui.input(|i| i.focused) {
                            ui.ctx().request_repaint();
                        }
                        if field.has_focus() {
                            edit.focus = false;
                            let mut state = egui::TextEdit::load_state(ui.ctx(), field.id).unwrap_or_default();
                            let end = egui::text::CCursor::new(crate::sketch_ui::format_value(*distance).chars().count());
                            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
                            state.store(ui.ctx(), field.id);
                        }
                    }
                    // Enter in the box accepts the value and the feature in one go.
                    if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        decision = Some(true);
                    }
                });
            });
        } else {
            edit.focus = false;
        }

        let changed = edit.draft != before;
        self.finish_inspector(ui, changed, decision);
    }

    /// The end of every feature panel: show what went wrong, rebuild if a value changed, and close on accept or cancel.
    fn finish_inspector(&mut self, ui: &mut egui::Ui, changed: bool, decision: Option<bool>) {
        if let Some(error) = self.editing.as_ref().and_then(|e| e.error.as_ref()) {
            ui.add_space(10.0);
            egui::Frame::new().fill(theme::bad().gamma_multiply(0.10)).stroke(Stroke::new(1.0, theme::bad().gamma_multiply(0.5))).corner_radius(theme::RADIUS).inner_margin(8).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(format!("{}  {}", icon::WARNING, error.message)).color(theme::bad()));
                if let Some(hint) = &error.hint {
                    ui.label(RichText::new(hint).size(12.0).color(theme::muted()));
                }
            });
        }
        if changed {
            self.apply_draft();
        }
        if let Some(keep) = decision {
            if !keep || self.editing.as_ref().is_some_and(|e| e.error.is_none()) {
                self.finish_edit(keep);
            }
        }
    }

    /// The panel for patterns, mirrors, sweeps and lofts.
    fn repeat_inspector(&mut self, ui: &mut egui::Ui) {
        let sketches = self.sketch_ids();
        let Some(edit) = &mut self.editing else { return };
        let before = edit.draft.clone();
        let (glyph, what) = match &edit.draft.kind {
            FeatureKind::LinearPattern { feature, .. } => (icon::DOTS_THREE, format!("Linear pattern of {feature}")),
            FeatureKind::CircularPattern { feature, .. } => (icon::CIRCLES_THREE, format!("Circular pattern of {feature}")),
            FeatureKind::Mirror { feature, .. } => (icon::FLIP_HORIZONTAL, format!("Mirror of {feature}")),
            FeatureKind::Sweep { .. } => (icon::WAVE_SINE, "Sweep: moves an outline along a path".to_string()),
            _ => (icon::STACK, "Loft: joins outlines with a smooth skin".to_string()),
        };
        let mut decision = Self::inspector_header(ui, glyph, &edit.draft.id, &what, edit.error.is_none(), "Keep the changes  (Enter)", "Discard the changes  (Esc)");
        let mut focus = edit.focus;
        let mut number = |ui: &mut egui::Ui, label: &str, value: &mut f64, suffix: &str, range: std::ops::RangeInclusive<f64>, first: bool| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).color(theme::muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let field = ui.add(egui::DragValue::new(value).speed(0.25).range(range).custom_formatter(|v, _| crate::sketch_ui::format_value(v)).custom_parser(crate::sketch_ui::parse_value).suffix(suffix).update_while_editing(false).min_size(egui::vec2(120.0, theme::HIT)));
                    if first && focus {
                        field.request_focus();
                        ui.ctx().request_repaint();
                        focus = !field.has_focus();
                    }
                    if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        decision = Some(true);
                    }
                });
            });
        };
        let count_row = |ui: &mut egui::Ui, count: &mut usize| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Count, with the original").color(theme::muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(egui::DragValue::new(count).speed(0.08).range(2..=500).min_size(egui::vec2(120.0, theme::HIT)));
                });
            });
        };
        // Pick a model axis for a direction, an axis of rotation or the normal of a mirror plane.
        let axis_row = |ui: &mut egui::Ui, names: [&str; 3], vector: &mut [f64; 3]| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let width = (ui.available_width() - 8.0) / 3.0;
                for (k, name) in names.iter().enumerate() {
                    let on = vector[k].abs() > 0.99;
                    if ui.add(egui::Button::new(*name).selected(on).min_size(egui::vec2(width, theme::HIT))).clicked() {
                        *vector = [0.0; 3];
                        vector[k] = 1.0;
                    }
                }
            });
        };
        let op_row = |ui: &mut egui::Ui, op: &mut Op| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let width = (ui.available_width() - 4.0) / 2.0;
                for (value, name) in [(Op::Add, "Add"), (Op::Cut, "Cut")] {
                    if ui.add(egui::Button::new(name).selected(*op == value).min_size(egui::vec2(width, theme::HIT))).clicked() {
                        *op = value;
                    }
                }
            });
        };
        match &mut edit.draft.kind {
            FeatureKind::LinearPattern { direction, spacing, count, .. } => {
                Self::section(ui, "Copies");
                number(ui, "Spacing", spacing, " mm", -1.0e5..=1.0e5, true);
                count_row(ui, count);
                Self::section(ui, "Direction");
                axis_row(ui, ["Along X", "Along Y", "Along Z"], direction);
                ui.label(RichText::new("A negative spacing goes the other way.").size(12.0).color(theme::muted()));
            }
            FeatureKind::CircularPattern { axis, count, angle, .. } => {
                Self::section(ui, "Copies");
                count_row(ui, count);
                number(ui, "Spread over", angle, "°", 1.0..=360.0, true);
                Self::section(ui, "Around");
                axis_row(ui, ["X axis", "Y axis", "Z axis"], axis);
                ui.label(RichText::new("The axis passes through the origin.").size(12.0).color(theme::muted()));
            }
            FeatureKind::Mirror { normal, .. } => {
                Self::section(ui, "Across");
                axis_row(ui, ["Right plane", "Top plane", "Front plane"], normal);
            }
            FeatureKind::Sweep { profile, path, op } => {
                Self::section(ui, "Outline");
                egui::ComboBox::from_id_salt("sweep profile").width(ui.available_width()).selected_text(profile.clone()).show_ui(ui, |ui| {
                    for s in &sketches {
                        ui.selectable_value(profile, s.clone(), s);
                    }
                });
                Self::section(ui, "Path");
                egui::ComboBox::from_id_salt("sweep path").width(ui.available_width()).selected_text(path.clone()).show_ui(ui, |ui| {
                    for s in &sketches {
                        ui.selectable_value(path, s.clone(), s);
                    }
                });
                Self::section(ui, "Result");
                op_row(ui, op);
            }
            FeatureKind::Loft { sketches: chosen, ruled, op } => {
                Self::section(ui, "Outlines, in order");
                for s in &sketches {
                    let mut on = chosen.contains(s);
                    if ui.checkbox(&mut on, s).changed() {
                        if on {
                            chosen.push(s.clone());
                            chosen.sort_by_key(|c| sketches.iter().position(|s| s == c));
                        } else {
                            chosen.retain(|c| c != s);
                        }
                    }
                }
                ui.checkbox(ruled, "Flat sides between outlines");
                Self::section(ui, "Result");
                op_row(ui, op);
            }
            _ => {}
        }
        edit.focus = focus && matches!(edit.draft.kind, FeatureKind::LinearPattern { .. } | FeatureKind::CircularPattern { .. });
        let changed = edit.draft != before;
        self.finish_inspector(ui, changed, decision);
    }

    fn hole_inspector(&mut self, ui: &mut egui::Ui) {
        let Some(edit) = &mut self.editing else { return };
        let before = edit.draft.clone();
        let mut decision = Self::inspector_header(ui, icon::CROSSHAIR, &edit.draft.id, "Hole: drills into a face", edit.error.is_none(), "Keep the hole  (Enter)", "Discard it  (Esc)");
        let FeatureKind::Hole { centers, diameter, depth, counterbore, countersink, reverse, .. } = &mut edit.draft.kind else { return };
        let mut focus = edit.focus;
        let mut number = |ui: &mut egui::Ui, label: &str, value: &mut f64, suffix: &str, first: bool| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).color(theme::muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let field = ui.add(egui::DragValue::new(value).speed(0.1).range(0.01..=1.0e5).custom_formatter(|v, _| crate::sketch_ui::format_value(v)).custom_parser(crate::sketch_ui::parse_value).suffix(suffix).update_while_editing(false).min_size(egui::vec2(120.0, theme::HIT)));
                    if first && focus {
                        field.request_focus();
                        if ui.input(|i| i.focused) {
                            ui.ctx().request_repaint();
                        }
                        focus = !field.has_focus();
                    }
                    if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        decision = Some(true);
                    }
                });
            });
        };

        Self::section(ui, "Type");
        // 0 plain, 1 counterbored, 2 countersunk.
        let mut kind = if counterbore.is_some() { 1 } else if countersink.is_some() { 2 } else { 0 };
        let was = kind;
        ui.horizontal(|ui| {
            ui.selectable_value(&mut kind, 0, "Plain");
            ui.selectable_value(&mut kind, 1, "Counterbore");
            ui.selectable_value(&mut kind, 2, "Countersink");
        });
        if kind != was {
            *counterbore = (kind == 1).then_some(sprocky_core::Counterbore { diameter: (*diameter * 1.8 * 2.0).round() / 2.0, depth: *diameter });
            *countersink = (kind == 2).then_some(sprocky_core::Countersink { diameter: (*diameter * 2.0 * 2.0).round() / 2.0, angle: 90.0 });
        }
        // Clearance holes for metric screws (ISO 273, medium fit), with typical head recesses.
        // (name, hole, counterbore diameter and depth for a socket head, countersink diameter for a flat head)
        const SCREWS: [(&str, f64, f64, f64, f64); 7] = [("M3", 3.4, 6.5, 3.4, 6.7), ("M4", 4.5, 8.0, 4.6, 9.4), ("M5", 5.5, 10.0, 5.7, 11.5), ("M6", 6.6, 11.0, 6.8, 13.5), ("M8", 9.0, 15.0, 9.0, 18.0), ("M10", 11.0, 18.0, 11.0, 22.0), ("M12", 13.5, 20.0, 13.0, 26.5)];
        ui.horizontal(|ui| {
            ui.label(RichText::new("For a screw").color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let current = SCREWS.iter().find(|s| (s.1 - *diameter).abs() < 1e-9).map_or("Custom", |s| s.0);
                egui::ComboBox::from_id_salt("screw size").width(104.0).selected_text(current).show_ui(ui, |ui| {
                    for (name, hole, bore, bore_depth, sink) in SCREWS {
                        if ui.selectable_label(current == name, format!("{name}  ·  {hole} mm")).clicked() {
                            *diameter = hole;
                            if let Some(c) = counterbore {
                                (c.diameter, c.depth) = (bore, bore_depth);
                            }
                            if let Some(c) = countersink {
                                c.diameter = sink;
                            }
                        }
                    }
                });
            });
        });
        number(ui, "Diameter", diameter, " mm", true);
        if let Some(c) = counterbore {
            number(ui, "Counterbore diameter", &mut c.diameter, " mm", false);
            number(ui, "Counterbore depth", &mut c.depth, " mm", false);
        }
        if let Some(c) = countersink {
            number(ui, "Countersink diameter", &mut c.diameter, " mm", false);
            number(ui, "Countersink angle", &mut c.angle, "°", false);
        }

        Self::section(ui, "Depth");
        let mut through = depth.is_none();
        if ui.checkbox(&mut through, "Right through").changed() {
            *depth = (!through).then_some((*diameter * 2.0).max(1.0));
        }
        if let Some(d) = depth {
            number(ui, "Depth", d, " mm", false);
        }
        ui.checkbox(reverse, "Drill the other way");

        Self::section(ui, "Positions on the face");
        let mut remove = None;
        let only = centers.len() == 1;
        for (i, centre) in centers.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{}", i + 1)).color(theme::muted()));
                for (axis, value) in ["X", "Y"].iter().zip(centre.iter_mut()) {
                    ui.add(egui::DragValue::new(value).speed(0.25).prefix(format!("{axis} ")).custom_formatter(|v, _| crate::sketch_ui::format_value(v)).custom_parser(crate::sketch_ui::parse_value).update_while_editing(false).min_size(egui::vec2(88.0, theme::HIT)));
                }
                if !only && ui.add(egui::Button::new(RichText::new(icon::X).color(theme::muted())).frame(false)).on_hover_text("Remove this hole").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            centers.remove(i);
        }
        if ui.button(format!("{}  Another hole", icon::PLUS)).on_hover_text("Adds one beside the last; set where it goes with X and Y").clicked() {
            let last = centers.last().copied().unwrap_or([0.0, 0.0]);
            centers.push([last[0] + (*diameter * 3.0).round().max(5.0), last[1]]);
        }
        ui.add_space(4.0);
        ui.label(RichText::new("X and Y are measured on the face, from the point of it nearest the model's origin.").size(12.0).color(theme::muted()));

        edit.focus = focus;
        let changed = edit.draft != before;
        self.finish_inspector(ui, changed, decision);
    }

    /// The panel for features set by one number: fillet, chamfer, shell, revolve.
    fn blend_inspector(&mut self, ui: &mut egui::Ui) {
        if self.editing.as_ref().is_some_and(|e| matches!(e.draft.kind, FeatureKind::LinearPattern { .. } | FeatureKind::CircularPattern { .. } | FeatureKind::Mirror { .. } | FeatureKind::Sweep { .. } | FeatureKind::Loft { .. })) {
            return self.repeat_inspector(ui);
        }
        if self.editing.as_ref().is_some_and(|e| matches!(e.draft.kind, FeatureKind::Hole { .. })) {
            return self.hole_inspector(ui);
        }
        let Some(edit) = &mut self.editing else { return };
        let before = edit.draft.clone();
        let error_free = edit.error.is_none();
        let id = edit.draft.id.clone();
        // (icon, what it does, name of the number, the number, its unit, largest value, notes below)
        let (glyph, what, label, size, unit, most, note): (&str, &str, &str, &mut f64, &str, f64, String) = match &mut edit.draft.kind {
            FeatureKind::Fillet { edges, radius } => (icon::ARROW_ELBOW_DOWN_RIGHT, "Fillet: rounds edges", "Radius", radius, " mm", 1.0e5, format!("{} edge(s). Click edges in the view to add or remove them.", edges.len())),
            FeatureKind::Chamfer { edges, distance } => (icon::POLYGON, "Chamfer: bevels edges", "Distance", distance, " mm", 1.0e5, format!("{} edge(s). Click edges in the view to add or remove them.", edges.len())),
            FeatureKind::Shell { thickness, open } => (icon::BOUNDING_BOX, "Shell: hollows the part", "Wall thickness", thickness, " mm", 1.0e5, format!("{} face(s) left open.", open.len())),
            FeatureKind::Revolve { angle, sketch, .. } => (icon::ARROWS_CLOCKWISE, "Revolve: turns a sketch about its centerline", "Angle", angle, "°", 360.0, format!("From {sketch}, about its centerline.")),
            _ => return,
        };
        let mut decision = Self::inspector_header(ui, glyph, &id, what, error_free, "Keep the changes  (Enter)", "Discard the changes  (Esc)");

        Self::section(ui, "Size");
        let mut focus = edit.focus;
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let field = ui.add(
                    egui::DragValue::new(size)
                        .speed(0.1)
                        .range(0.001..=most)
                        .custom_formatter(|v, _| crate::sketch_ui::format_value(v))
                        .custom_parser(crate::sketch_ui::parse_value)
                        .suffix(unit)
                        .update_while_editing(false)
                        .min_size(egui::vec2(120.0, theme::HIT)),
                );
                if focus {
                    field.request_focus();
                    ui.ctx().request_repaint();
                    if field.has_focus() {
                        focus = false;
                    }
                }
                if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    decision = Some(true);
                }
            });
        });
        ui.add_space(2.0);
        ui.label(RichText::new(note).size(12.0).color(theme::muted()));
        edit.focus = focus;

        if let FeatureKind::Revolve { op, reverse, .. } = &mut edit.draft.kind {
            Self::section(ui, "Result");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let flip = egui::Button::new(RichText::new(icon::ARROWS_DOWN_UP).size(15.0)).selected(*reverse).min_size(egui::vec2(30.0, theme::HIT));
                if ui.add(flip).on_hover_text("Turn the other way").clicked() {
                    *reverse = !*reverse;
                }
                let width = (ui.available_width() - 4.0) / 2.0;
                for (value, name) in [(Op::Add, "Add"), (Op::Cut, "Cut")] {
                    if ui.add(egui::Button::new(name).selected(*op == value).min_size(egui::vec2(width, theme::HIT))).clicked() {
                        *op = value;
                    }
                }
            });
        }
        if let FeatureKind::Fillet { edges, .. } | FeatureKind::Chamfer { edges, .. } = &mut edit.draft.kind {
            ui.add_space(2.0);
            if ui.add_enabled(!edges.is_empty(), egui::Button::new("Clear edges")).clicked() {
                edges.clear();
            }
        }

        let changed = edit.draft != before;
        self.finish_inspector(ui, changed, decision);
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(4.0);
            if let Some(doc) = &self.assembly {
                let hint = if doc.assembly.parts.is_empty() { "Add parts on the left, then click a face or edge on one and on another to join them." } else { "Click a face or edge on one part, then on another, to mate them. Round edges stand for the centre of a hole or shaft." };
                ui.label(RichText::new(hint).color(theme::muted()));
                return;
            }
            // Whatever is selected is measured, with nothing to switch on.
            if let (true, Some(measured)) = (self.sketch.is_none() && self.editing.is_none(), self.measurement()) {
                ui.label(RichText::new(format!("{}  {measured}", icon::RULER)).color(theme::text()));
                ui.separator();
            }
            let hint = if let Some(s) = &self.sketch {
                s.hint()
            } else if self.editing.as_ref().is_some_and(|e| e.pick_face) {
                "Click the flat face the extrusion should stop at."
            } else if self.editing.as_ref().is_some_and(|e| matches!(e.draft.kind, FeatureKind::Fillet { .. } | FeatureKind::Chamfer { .. })) {
                "Click edges to add or remove them. Type a size; Enter keeps the feature, Esc discards it."
            } else if self.editing.is_some() {
                "Type a distance; the model updates as you go. Enter keeps the feature, Esc discards it."
            } else if let Some(doc) = &self.drawing {
                doc.hint()
            } else if self.plane_pick {
                "Click a plane or a flat face to sketch on it. Esc cancels."
            } else if !self.selected_edges.is_empty() {
                "Fillet rounds the selected edges, Chamfer bevels them. Shift-click adds more edges."
            } else if self.selected_face.is_some() {
                "Press S to sketch on this face, N to look straight at it, or use Shell to hollow the part through it."
            } else if self.selected_plane.is_some() {
                "Press S to sketch on it, or N to look straight at it."
            } else if self.engine.features().is_empty() {
                "Double-click a plane to sketch on it. Drag to orbit, right-drag to pan, scroll to zoom."
            } else {
                "Click an edge or a flat face to select it; double-click a face to sketch on it. Drag to orbit, right-drag to pan."
            };
            ui.label(RichText::new(hint).size(12.0).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(4.0);
                ui.label(RichText::new("mm").size(12.0).color(theme::faint()));
                if let Some(s) = &self.sketch {
                    let (text, color) = s.status_text();
                    ui.label(RichText::new(text).size(12.0).color(color));
                } else if let Some(body) = self.engine.state().body {
                    let size: Vec<String> = (0..3).map(|k| crate::sketch_ui::format_value(((body.bbox_max[k] - body.bbox_min[k]) * 100.0).round() / 100.0)).collect();
                    ui.label(RichText::new(format!("{} × {} × {}   ·   {:.2} cm³   ·   {} faces", size[0], size[1], size[2], body.volume / 1000.0, body.faces)).size(12.0).color(theme::muted()));
                }
            });
        });
    }

    fn viewport(&mut self, ui: &mut egui::Ui) {
        // A drawing has a sheet where a model has a 3D view.
        if let Some(doc) = &mut self.drawing {
            if doc.canvas(ui) {
                self.modified = true;
            }
            return;
        }
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let sketching = self.sketch.is_some();

        // Navigation. Mouse: drag orbits, right-drag pans, wheel zooms.
        // Trackpad: two fingers orbit (pan while sketching), Shift swaps them, pinch zooms.
        if response.hovered() {
            let (events, pinch, shift, hover) = ui.input(|i| (i.events.clone(), i.zoom_delta(), i.modifiers.shift, i.pointer.hover_pos()));
            for event in events {
                if let egui::Event::MouseWheel { unit, delta, modifiers, .. } = event {
                    if modifiers.ctrl || modifiers.command {
                        continue; // arrives as a pinch
                    }
                    match unit {
                        egui::MouseWheelUnit::Point => {
                            if sketching != shift {
                                self.camera.pan(delta, rect);
                            } else {
                                self.camera.orbit(delta);
                            }
                        }
                        _ => self.camera.zoom((delta.y * 0.2).exp(), hover, rect),
                    }
                    self.scene_dirty = true;
                }
            }
            if pinch != 1.0 {
                self.camera.zoom(pinch, hover, rect);
                self.scene_dirty = true;
            }
        }
        let shift = ui.input(|i| i.modifiers.shift);
        // In an assembly, a drag that starts on a part that can move takes hold of the part; anywhere else it turns the view.
        if response.drag_started_by(egui::PointerButton::Primary) && !shift && !self.pose_stale {
            if let (Some(doc), Some(p)) = (&mut self.assembly, ui.input(|i| i.pointer.press_origin())) {
                let (origin, dir) = self.camera.ray(p, rect);
                if let Some((triangle, t)) = self.faces.pick_triangle(origin, dir) {
                    let (part, at) = (self.tri_owner.get(triangle).copied().unwrap_or(u32::MAX) as usize, origin + dir * t);
                    if let Some(grab) = doc.drag_start(part, at) {
                        self.dragging_part = Some((part, grab, at));
                        self.modified = true;
                    }
                }
            }
        }
        if let Some((part, grab, held)) = self.dragging_part {
            match (response.dragged_by(egui::PointerButton::Primary), ui.input(|i| i.pointer.interact_pos()), &mut self.assembly) {
                (true, Some(p), Some(doc)) => {
                    // The point follows the pointer in the plane facing the viewer through where it was taken hold of.
                    let (origin, dir) = self.camera.ray(p, rect);
                    let facing = self.camera.ray(rect.center(), rect).1;
                    let along = dir.dot(facing);
                    if along.abs() > 1e-6 {
                        doc.drag_to(part, grab, origin + dir * ((held - origin).dot(facing) / along));
                    }
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                }
                _ => self.dragging_part = None,
            }
        }
        let primary = !sketching && self.dragging_part.is_none() && response.dragged_by(egui::PointerButton::Primary);
        if response.dragged_by(egui::PointerButton::Middle) || (primary && !shift) {
            self.camera.orbit(response.drag_delta());
            self.scene_dirty = true;
        } else if response.dragged_by(egui::PointerButton::Secondary) || (primary && shift) {
            self.camera.pan(response.drag_delta(), rect);
            self.scene_dirty = true;
        }
        if self.camera.tick(self.now) {
            self.scene_dirty = true;
            ui.ctx().request_repaint();
        }

        // The 3D image, redrawn only when something changed.
        let ppp = ui.ctx().pixels_per_point();
        let size = [(rect.width() * ppp).round() as u32, (rect.height() * ppp).round() as u32];
        // The section plane sits within the body's extent along its axis; the far side (or the near, flipped) is taken away.
        let section = self.section.filter(|_| !sketching).and_then(|s| {
            let mesh = self.last_mesh.as_ref()?;
            let (low, high) = mesh.positions.iter().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p[s.axis]), h.max(p[s.axis])));
            let mut at = Vec3::ZERO;
            at[s.axis] = (low + high) / 2.0 + s.at * (high - low) / 2.0;
            let mut away = Vec3::ZERO;
            away[s.axis] = if s.flip { -1.0 } else { 1.0 };
            Some((at, away))
        });
        if let (Some(scene), Some(render)) = (&mut self.scene, &self.render) {
            let texture = if self.scene_dirty || size != self.last_size { Some(scene.render(render, &self.camera, size, ppp, if sketching { 0.22 } else { 1.0 }, [self.hover_face.filter(|_| !sketching), self.selected_face.filter(|_| !sketching)], self.display, section)) } else { scene.texture() };
            self.scene_dirty = false;
            self.last_size = size;
            if let Some(texture) = texture {
                ui.painter().image(texture, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            }
        } else {
            ui.painter().rect_filled(rect, 0.0, theme::viewport());
        }

        self.draw_sketch_features(ui, rect);
        if let Some(mut session) = self.sketch.take() {
            session.ui(ui, rect, &response, &self.camera);
            session.dim_editor(ui.ctx());
            if let Some(message) = session.message.take() {
                self.toast(ToastKind::Bad, message, None);
            }
            self.sketch = Some(session);
        } else {
            self.pick_in_view(ui, rect, &response);
        }

        self.origin_triad(ui, rect);
        self.view_controls(ui, rect);
        // What the motion has to say: where it binds, what the collision check found.
        let notices = self.assembly.as_ref().map(|d| d.notices()).unwrap_or_default();
        if !notices.is_empty() {
            let card = Rect::from_min_size(rect.left_top() + egui::vec2(12.0, 12.0), egui::vec2(380.0_f32.min(rect.width() - 24.0), 0.0));
            let mut dismiss = false;
            ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_min_size(card.min, egui::vec2(card.width(), rect.height() - 24.0))), |ui| {
                egui::Frame::new().fill(theme::raised()).stroke(Stroke::new(1.0, theme::border())).corner_radius(8).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Motion").size(12.0).color(theme::muted()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            dismiss = ui.add(egui::Button::new(RichText::new(icon::X).size(11.0).color(theme::faint())).frame(false)).on_hover_text("Dismiss").clicked();
                        });
                    });
                    for (line, good) in &notices {
                        ui.add(egui::Label::new(RichText::new(line).size(12.5).color(if *good { theme::good() } else { theme::bad() })).wrap());
                    }
                });
            });
            if dismiss {
                if let Some(doc) = &mut self.assembly {
                    doc.dismiss_notices();
                }
            }
        }
        // The section's controls, along the bottom of the view.
        if let Some(mut section) = self.section.filter(|_| !sketching) {
            let before = section;
            let bar = Rect::from_center_size(egui::pos2(rect.center().x, rect.bottom() - 30.0), egui::vec2(430.0, 36.0));
            ui.painter().rect(bar, 8.0, theme::raised(), Stroke::new(1.0, theme::border()), egui::StrokeKind::Inside);
            ui.scope_builder(egui::UiBuilder::new().max_rect(bar.shrink2(egui::vec2(10.0, 4.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
                ui.label(RichText::new(format!("{}  Section", icon::SQUARE_HALF)).color(theme::muted()));
                for (k, name) in ["X", "Y", "Z"].iter().enumerate() {
                    ui.selectable_value(&mut section.axis, k, *name).on_hover_text(format!("Cut square to the {name} axis"));
                }
                ui.add(egui::Slider::new(&mut section.at, -1.0..=1.0).show_value(false)).on_hover_text("Where the cut is, from one end of the part to the other");
                if ui.button("Flip").on_hover_text("Take away the other side").clicked() {
                    section.flip = !section.flip;
                }
                if ui.add(egui::Button::new(RichText::new(icon::X).color(theme::muted())).frame(false)).on_hover_text("Close the section  (X)").clicked() {
                    self.pending.push(Action::ToggleSection);
                }
            });
            if section != before {
                self.section = Some(section);
                self.scene_dirty = true;
            }
        }
        self.mode_banner(ui, rect);
        if self.engine.features().is_empty() && !sketching && !self.plane_pick && self.assembly.is_none() {
            self.welcome(ui, rect);
        }
    }

    /// Pointing at the part: edges, flat faces and planes light up under the
    /// pointer, and a click selects them or, while a feature is open, feeds it.
    fn pick_in_view(&mut self, ui: &mut egui::Ui, rect: Rect, response: &egui::Response) {
        let blend = self.editing.as_ref().is_some_and(|e| matches!(e.draft.kind, FeatureKind::Fillet { .. } | FeatureKind::Chamfer { .. }));
        let pick_face = self.editing.as_ref().is_some_and(|e| e.pick_face);
        let free = self.editing.is_none();
        let pointer = response.hover_pos().filter(|_| !response.dragged());

        // Edges first: they are thin, so they win over the face behind them.
        let edge = pointer.filter(|_| (free && !self.plane_pick) || blend).and_then(|p| {
            // An edge hidden behind the part cannot be picked: look along the line of sight to it.
            let depth = |w: Vec3| match self.camera.project(w, rect) {
                Some(s) => {
                    let (origin, dir) = self.camera.ray(s, rect);
                    let d = (w - origin).dot(dir);
                    if self.display != Display::Wireframe && self.faces.pick(origin, dir).is_some_and(|(_, t)| t < d - 0.05) {
                        f32::INFINITY
                    } else {
                        d
                    }
                }
                None => f32::INFINITY,
            };
            self.edges.pick(|w| self.camera.project(w, rect).map(|s| [s.x, s.y]), depth, [p.x, p.y], 6.0)
        });
        // In an assembly a corner can be picked too, and wins over the edges that meet there.
        let corner = pointer.filter(|_| free && self.assembly.is_some() && !self.pose_stale).and_then(|p| {
            self.edges
                .corners()
                .into_iter()
                .filter_map(|(at, id)| {
                    let on_screen = self.camera.project(at, rect)?;
                    let (origin, dir) = self.camera.ray(on_screen, rect);
                    let far = (at - origin).dot(dir);
                    let hidden = self.display != Display::Wireframe && self.faces.pick(origin, dir).is_some_and(|(_, t)| t < far - 0.05);
                    (on_screen.distance(p) < 8.0 && !hidden).then_some((far, at, id))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, at, id)| (at, id))
        });
        if corner != self.hover_corner {
            self.hover_corner = corner;
            ui.ctx().request_repaint();
        }
        let edge = edge.filter(|_| corner.is_none());
        self.hover_edge = edge;
        let hit = pointer.filter(|_| edge.is_none() && (free || pick_face)).and_then(|p| {
            let (origin, dir) = self.camera.ray(p, rect);
            self.faces.pick(origin, dir)
        });
        let face = hit.map(|h| h.0).filter(|f| *f != CURVED);
        if face != self.hover_face {
            self.hover_face = face;
            self.scene_dirty = true;
            ui.ctx().request_repaint();
        }
        let plane = if free { self.planes(ui, rect, response, hit.is_some() || edge.is_some()) } else { None };

        // Selected and pointed-at edges, drawn over the part.
        let painter = ui.painter_at(rect);
        let chosen: Vec<u32> = match self.editing.as_ref().map(|e| &e.draft.kind) {
            Some(FeatureKind::Fillet { edges, .. } | FeatureKind::Chamfer { edges, .. }) => edges.iter().filter_map(|p| self.edges.find(*p)).collect(),
            _ => self.selected_edges.clone(),
        };
        // While a fillet is open its edges are no longer there to see, so they are drawn lightly.
        let quiet = if blend { 0.45 } else { 1.0 };
        for (id, width, color) in chosen.iter().map(|id| (*id, 3.0, theme::accent().gamma_multiply(quiet))).chain(edge.map(|id| (id, 3.0, theme::select()))) {
            for (a, b) in self.edges.lines(id) {
                if let (Some(a), Some(b)) = (self.camera.project(a, rect), self.camera.project(b, rect)) {
                    painter.line_segment([a, b], Stroke::new(width, color));
                }
            }
        }

        // Corners: the one under the pointer, and those picked for a mate.
        let picked = self.assembly.as_ref().map(|d| d.picked_corners()).unwrap_or_default();
        for (at, color) in picked.iter().map(|at| (*at, theme::accent())).chain(corner.map(|c| (c.0, theme::select()))) {
            if let Some(s) = self.camera.project(at, rect) {
                painter.circle_filled(s, 5.0, color);
                painter.circle_stroke(s, 5.0, Stroke::new(1.0, theme::panel()));
            }
        }

        if let (true, Some((at, id)), Some(doc)) = (free && response.clicked(), corner, &mut self.assembly) {
            doc.pick_corner(id, at);
            self.selected_edges.clear();
            self.selected_face = None;
            self.scene_dirty = true;
        } else if blend {
            if let (true, Some(id)) = (response.clicked(), edge) {
                if let (Some(point), Some(edit)) = (self.edges.point_on(id), &mut self.editing) {
                    if let FeatureKind::Fillet { edges, .. } | FeatureKind::Chamfer { edges, .. } = &mut edit.draft.kind {
                        // A second click on an edge takes it out again.
                        let had = edges.len();
                        let map = &self.edges;
                        edges.retain(|p| map.find(*p) != Some(id));
                        if edges.len() == had {
                            edges.push(point);
                        }
                    }
                }
                self.apply_draft();
            }
        } else if pick_face {
            if response.clicked() {
                match face.and_then(|f| self.faces.faces.get(f as usize)) {
                    Some(f) => {
                        let (n, d) = (f.normal, f.offset);
                        let tidy = |v: f32| (v as f64 * 1e6).round() / 1e6 + 0.0;
                        if let Some(edit) = &mut self.editing {
                            if let FeatureKind::Extrude { extent, .. } = &mut edit.draft.kind {
                                *extent = Extent::UpTo { point: [tidy(n.x * d), tidy(n.y * d), tidy(n.z * d)], normal: [tidy(n.x), tidy(n.y), tidy(n.z)] };
                            }
                            edit.pick_face = false;
                        }
                        self.apply_draft();
                    }
                    None if hit.is_some() => self.toast(ToastKind::Info, "That face is curved.", Some("An extrusion can stop at a flat face.".into())),
                    None => {}
                }
            }
        } else if free {
            let sketch_here = |app: &mut Self| match (face.and_then(|f| app.faces.sketch_plane(f)), plane) {
                (Some(on_face), _) => app.start_sketch(None, on_face, SketchGeometry::default()),
                (None, Some(i)) => app.pending.push(origin_planes()[i].2),
                (None, None) => {}
            };
            if response.double_clicked() && edge.is_none() {
                sketch_here(self);
            } else if response.clicked() {
                let adding = ui.input(|i| i.modifiers.shift || i.modifiers.command);
                if self.plane_pick && (face.is_some() || plane.is_some()) {
                    sketch_here(self);
                } else if self.plane_pick && hit.is_some() {
                    self.toast(ToastKind::Info, "That face is curved.", Some("A sketch needs a flat face or a plane.".into()));
                } else if let Some(id) = edge {
                    if !adding {
                        self.selected_edges.clear();
                    }
                    match self.selected_edges.iter().position(|e| *e == id) {
                        Some(i) => drop(self.selected_edges.remove(i)),
                        None => self.selected_edges.push(id),
                    }
                    self.selected = None;
                    self.selected_face = None;
                    self.selected_plane = None;
                    self.scene_dirty = true;
                } else {
                    self.selected = None;
                    self.selected_edges.clear();
                    self.selected_face = face;
                    self.selected_plane = if face.is_some() { None } else { plane };
                    self.scene_dirty = true;
                }
            }
        }
        if edge.is_some() || face.is_some() || plane.is_some() || corner.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }

    /// Finished sketches, drawn over the 3D view so you can see what an extrude will use.
    fn draw_sketch_features(&self, ui: &egui::Ui, rect: Rect) {
        let features = self.engine.features();
        let editing_id = self.sketch.as_ref().and_then(|s| s.feature_id.clone());
        let painter = ui.painter_at(rect);
        for feature in features {
            let FeatureKind::Sketch { plane, profiles, geometry } = &feature.kind else { continue };
            if feature.suppressed || editing_id.as_deref() == Some(feature.id.as_str()) {
                continue;
            }
            let selected = self.selected.as_deref() == Some(feature.id.as_str());
            let used = features.iter().any(|f| matches!(&f.kind, FeatureKind::Extrude { sketch, .. } if sketch == &feature.id));
            let previewed = self.editing.as_ref().is_some_and(|e| matches!(&e.draft.kind, FeatureKind::Extrude { sketch, .. } if sketch == &feature.id));
            if used && !selected && !previewed {
                continue; // absorbed into a feature; show it only on request
            }
            let Ok(frame) = plane.frame() else { continue };
            let stroke = Stroke::new(if selected { 2.2 } else { 1.5 }, if selected { theme::select() } else { theme::accent().gamma_multiply(0.85) });
            let mut outlines: Vec<Vec<[f64; 2]>> = Vec::new();
            if let Some(g) = geometry {
                outlines.extend(g.curves.iter().filter(|c| !c.construction).map(|c| curve_outline(g, &c.kind)));
            }
            for profile in profiles {
                outlines.extend(std::iter::once(&profile.outer).chain(&profile.holes).map(loop_outline));
            }
            for outline in outlines {
                let points: Vec<Pos2> = outline
                    .iter()
                    .filter_map(|p| {
                        let w = frame.to_3d(*p);
                        self.camera.project(Vec3::new(w[0] as f32, w[1] as f32, w[2] as f32), rect)
                    })
                    .collect();
                painter.line(points, stroke);
            }
        }
    }

    /// The X, Y, Z arrows at the model origin, always the same size on screen.
    fn origin_triad(&self, ui: &egui::Ui, rect: Rect) {
        let painter = ui.painter_at(rect);
        let Some(origin) = self.camera.project(Vec3::ZERO, rect) else { return };
        let length = self.camera.units_per_point(rect) * 34.0;
        for (axis, color) in [(Vec3::X, theme::AXIS_X), (Vec3::Y, theme::AXIS_Y), (Vec3::Z, theme::AXIS_Z)] {
            if let Some(tip) = self.camera.project(axis * length, rect) {
                painter.line_segment([origin, tip], Stroke::new(1.6, color.gamma_multiply(0.9)));
            }
        }
        painter.circle_filled(origin, 2.5, theme::muted());
    }

    /// The orientation widget (click an axis to look along it) and view buttons.
    fn view_controls(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let center = rect.right_top() + egui::vec2(-58.0, 58.0);
        let area = Rect::from_center_size(center, egui::vec2(92.0, 92.0));
        let response = ui.interact(area, ui.scope_id().with("view gizmo"), Sense::click());
        let painter = ui.painter_at(rect);
        painter.circle_filled(center, 44.0, theme::veil(response.hovered()));
        let inverse = self.camera.rotation.inverse();
        let mut ends: Vec<(Vec3, Color32, &str, Quat)> = vec![
            (Vec3::X, theme::AXIS_X, "X", Quat::from_rotation_y(FRAC_PI_2)),
            (Vec3::Y, theme::AXIS_Y, "Y", Quat::from_rotation_x(-FRAC_PI_2)),
            (Vec3::Z, theme::AXIS_Z, "Z", Quat::IDENTITY),
            (-Vec3::X, theme::AXIS_X, "", Quat::from_rotation_y(-FRAC_PI_2)),
            (-Vec3::Y, theme::AXIS_Y, "", Quat::from_rotation_x(FRAC_PI_2)),
            (-Vec3::Z, theme::AXIS_Z, "", Quat::from_rotation_y(std::f32::consts::PI)),
        ];
        ends.sort_by(|a, b| (inverse * a.0).z.total_cmp(&(inverse * b.0).z)); // far ones first
        let hover = response.hover_pos();
        let mut clicked = None;
        for (axis, color, label, rotation) in ends {
            let v = inverse * axis;
            let tip = center + egui::vec2(v.x, -v.y) * 31.0;
            let positive = !label.is_empty();
            let near = hover.is_some_and(|h| h.distance(tip) < 10.0);
            if positive {
                painter.line_segment([center, tip], Stroke::new(2.0, color));
                painter.circle_filled(tip, if near { 10.0 } else { 8.5 }, color);
                painter.text(tip, Align2::CENTER_CENTER, label, FontId::proportional(10.5), theme::viewport());
            } else {
                painter.circle_filled(tip, if near { 7.5 } else { 6.0 }, theme::viewport());
                painter.circle_stroke(tip, if near { 7.5 } else { 6.0 }, Stroke::new(1.5, color.gamma_multiply(0.8)));
            }
            if near && response.clicked() {
                clicked = Some(rotation);
            }
        }
        if let Some(rotation) = clicked {
            self.camera.look(rotation, self.now);
        }
        response.on_hover_text("Click an axis to look along it");

        let mut y = area.bottom() + 8.0;
        // The size the buttons above came out at, so the style buttons match them.
        let mut size = egui::vec2(theme::HIT, theme::HIT);
        for action in [Action::Fit, Action::ViewIso, Action::NormalTo, Action::ToggleProjection, Action::ToggleSection, Action::ToggleExplode, Action::CycleDisplay] {
            let slot = Rect::from_min_size(Pos2::new(rect.right() - 58.0 - theme::HIT / 2.0, y), egui::vec2(theme::HIT, theme::HIT));
            let (glyph, name) = action.info();
            let active = (action == Action::ToggleProjection && !self.camera.orthographic) || (action == Action::ToggleExplode && self.assembly.as_ref().is_some_and(|d| d.explode > 0.0));
            let tip = match action.shortcut() {
                Some(s) => format!("{name}  ({})", ui.ctx().format_shortcut(&s)),
                None => name.to_string(),
            };
            if !self.enabled(action) {
                continue;
            }
            if action == Action::CycleDisplay {
                // The button shows the style in use. A click opens the four styles in a row
                // to its left, and they stay until one is chosen (or the button is clicked again).
                let (_, now) = Action::Show(self.display).info();
                let slot = Rect::from_center_size(slot.center(), size);
                let fill = |on: bool| if on { theme::accent_wash() } else { theme::veil(true) };
                let main = ui.put(slot, egui::Button::new("").min_size(size).fill(fill(self.display_open)));
                display_icon(ui.painter(), slot.center(), self.display, theme::text());
                if main.on_hover_text(format!("Display style: {now}")).clicked() {
                    self.display_open = !self.display_open;
                }
                let open = ui.ctx().animate_bool_with_time(ui.scope_id().with("display styles"), self.display_open, 0.12);
                if open > 0.0 {
                    let styles = [Display::Wireframe, Display::HiddenRemoved, Display::Shaded, Display::ShadedEdges];
                    for (i, style) in styles.into_iter().enumerate() {
                        let offset = (i + 1) as f32 * (size.x + 4.0) * open;
                        let place = slot.translate(egui::vec2(-offset, 0.0));
                        let choice = Action::Show(style);
                        let tip = match choice.shortcut() {
                            Some(s) => format!("{}  ({})", choice.info().1, ui.ctx().format_shortcut(&s)),
                            None => choice.info().1.to_string(),
                        };
                        let button = ui.put(place, egui::Button::new("").min_size(size).fill(fill(self.display == style)));
                        display_icon(ui.painter(), place.center(), style, theme::text().gamma_multiply(open));
                        if button.on_hover_text(tip).clicked() && self.display_open {
                            self.display = style;
                            self.scene_dirty = true;
                            self.display_open = false;
                        }
                    }
                }
                y += theme::HIT + 4.0;
                continue;
            }
            let button = egui::Button::new(RichText::new(glyph).size(16.0)).selected(active).fill(theme::veil(true));
            let placed = ui.put(slot, button);
            size = placed.rect.size();
            if placed.on_hover_text(tip).clicked() {
                self.pending.push(action);
            }
            y += theme::HIT + 4.0;
        }
    }

    /// While a plane is being chosen: says so, top centre, with a way out.
    fn mode_banner(&mut self, ui: &mut egui::Ui, rect: Rect) {
        if !self.plane_pick {
            return;
        }
        let mut cancel = false;
        egui::Area::new(egui::Id::unique("mode banner")).order(egui::Order::Middle).pivot(Align2::CENTER_TOP).fixed_pos(rect.center_top() + egui::vec2(0.0, 12.0)).show(ui.ctx(), |ui| {
            egui::Frame::new().fill(theme::raised()).stroke(Stroke::new(1.0, theme::border())).corner_radius(6).inner_margin(egui::Margin::symmetric(10, 5)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::PENCIL_SIMPLE).size(16.0).color(theme::accent()));
                    ui.label(RichText::new("New sketch").strong());
                    ui.label(RichText::new("Click a plane or a flat face").color(theme::muted()));
                    ui.add_space(8.0);
                    cancel = ui.add(egui::Button::new(format!("{}  Cancel", icon::X))).on_hover_text("Stop choosing  (Esc)").clicked();
                });
            });
        });
        if cancel {
            self.plane_pick = false;
        }
    }

    /// First-run guidance: an empty window should say what to do, without covering the planes.
    fn welcome(&mut self, ui: &mut egui::Ui, rect: Rect) {
        egui::Area::new(egui::Id::unique("welcome")).order(egui::Order::Middle).pivot(Align2::CENTER_BOTTOM).fixed_pos(rect.center_bottom() - egui::vec2(0.0, 22.0)).show(ui.ctx(), |ui| {
            egui::Frame::new().fill(theme::panel()).stroke(Stroke::new(1.0, theme::border())).corner_radius(10).inner_margin(egui::Margin::symmetric(14, 8)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::PARALLELOGRAM).size(16.0).color(theme::accent()));
                    ui.label(RichText::new("Double-click a plane to start sketching").strong());
                    ui.label(RichText::new("or select one and press S").color(theme::muted()));
                    ui.add_space(8.0);
                    if ui.add(egui::Button::new(RichText::new(format!("{}  Open a file…", icon::FOLDER_OPEN)).color(theme::muted())).fill(Color32::TRANSPARENT)).clicked() {
                        self.pending.push(Action::Open);
                    }
                });
            });
        });
    }

    /// The Front, Top and Right planes. They show while the part is empty, while
    /// a plane is being chosen for a sketch, and when one is selected or pointed
    /// at in the tree. `covered` means the body is in front of them at the pointer.
    /// Returns the plane under the pointer.
    fn planes(&mut self, ui: &mut egui::Ui, rect: Rect, response: &egui::Response, covered: bool) -> Option<usize> {
        let visible = self.assembly.is_none() && self.editing.is_none() && (self.plane_pick || !self.has_body() || self.selected_plane.is_some() || self.tree_hover_plane.is_some());
        if !visible {
            self.hover_plane = None;
            return None;
        }
        let (center, half) = match self.scene.as_ref().and_then(|s| s.bounds) {
            Some((c, r)) => (c, r * 0.85),
            None => (Vec3::ZERO, 50.0),
        };
        let v = |a: [f64; 3]| Vec3::new(a[0] as f32, a[1] as f32, a[2] as f32);
        let mut quads = Vec::new();
        for (i, (plane, name, _)) in origin_planes().into_iter().enumerate() {
            let Ok(frame) = plane.frame() else { continue };
            let (x, y, n) = (v(frame.x), v(frame.y), v(frame.normal));
            let middle = center - n * center.dot(n); // the part's centre, dropped onto the plane
            let corners: Vec<Pos2> = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].into_iter().filter_map(|(a, b)| self.camera.project(middle + (x * a + y * b) * half, rect)).collect();
            if corners.len() != 4 {
                continue;
            }
            let area: f32 = (0..4).map(|k| corners[k].x * corners[(k + 1) % 4].y - corners[(k + 1) % 4].x * corners[k].y).sum::<f32>().abs() / 2.0;
            quads.push((i, name, corners, area, (middle, n)));
        }
        let inside = |corners: &[Pos2], p: Pos2| {
            let signs: Vec<bool> = (0..4).map(|k| (corners[(k + 1) % 4] - corners[k]).x * (p - corners[k]).y - (corners[(k + 1) % 4] - corners[k]).y * (p - corners[k]).x > 0.0).collect();
            signs.iter().all(|s| *s) || signs.iter().all(|s| !*s)
        };
        // How far along the view ray a plane is, to tell which one is in front.
        let depth = |(middle, n): (Vec3, Vec3), pos: Pos2| {
            let (origin, dir) = self.camera.ray(pos, rect);
            let denom = dir.dot(n);
            if denom.abs() < 1e-6 {
                f32::INFINITY
            } else {
                (middle - origin).dot(n) / denom
            }
        };
        let under_pointer = response.hover_pos().filter(|_| !covered).and_then(|p| quads.iter().filter(|q| q.3 > 400.0 && inside(&q.2, p)).min_by(|a, b| depth(a.4, p).total_cmp(&depth(b.4, p))).map(|q| q.0));
        self.hover_plane = self.tree_hover_plane.or(under_pointer);

        let painter = ui.painter_at(rect);
        for (i, name, corners, _, _) in &quads {
            let (tint, fill, width) = if self.selected_plane == Some(*i) {
                (theme::accent(), 60, 2.0)
            } else if self.hover_plane == Some(*i) {
                (theme::accent(), 44, 1.8)
            } else {
                (theme::accent().gamma_multiply(0.55), 13, 1.0)
            };
            let wash = Color32::from_rgba_unmultiplied(tint.r(), tint.g(), tint.b(), fill);
            painter.add(egui::Shape::convex_polygon(corners.clone(), wash, Stroke::new(width, tint)));
            // The name sits just inside the top-left corner, as on a drawing sheet.
            let at = corners[3] + (corners[1] - corners[3]) * 0.04;
            painter.text(at, Align2::LEFT_TOP, *name, FontId::proportional(12.0), if width > 1.0 { tint } else { theme::muted() });
        }

        under_pointer
    }

    fn toasts(&mut self, ctx: &egui::Context) {
        self.toasts.retain(|t| t.until > self.now);
        if self.toasts.is_empty() {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
        let bottom = ctx.content_rect().center_bottom() - egui::vec2(0.0, theme::STATUS_BAR + 14.0);
        let mut dismiss = None;
        egui::Area::new(egui::Id::unique("toasts")).order(egui::Order::Foreground).pivot(Align2::CENTER_BOTTOM).fixed_pos(bottom).show(ctx, |ui| {
            for (i, toast) in self.toasts.iter().enumerate() {
                let (color, glyph) = match toast.kind {
                    ToastKind::Info => (theme::accent(), icon::INFO),
                    ToastKind::Good => (theme::good(), icon::CHECK_CIRCLE),
                    ToastKind::Bad => (theme::bad(), icon::WARNING),
                };
                egui::Frame::new().fill(theme::raised()).stroke(Stroke::new(1.0, color.gamma_multiply(0.6))).corner_radius(10).inner_margin(egui::Margin::symmetric(12, 8)).shadow(egui::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(90) }).show(ui, |ui| {
                    ui.set_max_width(460.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(glyph).size(17.0).color(color));
                        ui.vertical(|ui| {
                            ui.label(&toast.text);
                            if let Some(detail) = &toast.detail {
                                ui.label(RichText::new(detail).size(12.0).color(theme::muted()));
                            }
                        });
                        if ui.add(egui::Button::new(icon::X).fill(Color32::TRANSPARENT).small()).clicked() {
                            dismiss = Some(i);
                        }
                    });
                });
                ui.add_space(4.0);
            }
        });
        if let Some(i) = dismiss {
            self.toasts.remove(i);
        }
    }

    /// Search every command by name (Cmd/Ctrl+K). Unavailable ones are shown dimmed, so you learn they exist.
    fn palette(&mut self, ctx: &egui::Context) {
        let Some(mut palette) = self.palette.take() else { return };
        let query = palette.query.to_lowercase();
        let matches: Vec<Action> = ALL_ACTIONS.iter().copied().filter(|a| query.split_whitespace().all(|word| a.info().1.to_lowercase().contains(word))).collect();
        palette.index = palette.index.min(matches.len().saturating_sub(1));
        let (up, down, enter, escape) = ctx.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape)));
        if down && palette.index + 1 < matches.len() {
            palette.index += 1;
        }
        if up {
            palette.index = palette.index.saturating_sub(1);
        }
        let mut chosen = None;
        let mut close = escape;
        let top = ctx.content_rect().center_top() + egui::vec2(0.0, 96.0);
        let area = egui::Area::new(egui::Id::unique("palette")).order(egui::Order::Foreground).pivot(Align2::CENTER_TOP).fixed_pos(top).show(ctx, |ui| {
            egui::Frame::new().fill(theme::raised()).stroke(Stroke::new(1.0, theme::border())).corner_radius(12).inner_margin(8).shadow(egui::Shadow { offset: [0, 10], blur: 40, spread: 0, color: Color32::from_black_alpha(140) }).show(ui, |ui| {
                ui.set_width(480.0);
                let edit = ui.add(egui::TextEdit::singleline(&mut palette.query).hint_text("Search commands…").desired_width(f32::INFINITY).frame(egui::Frame::NONE).margin(egui::vec2(8.0, 8.0)).font(FontId::proportional(15.0)));
                if palette.focus {
                    edit.request_focus();
                    palette.focus = false;
                }
                if edit.changed() {
                    palette.index = 0;
                }
                ui.separator();
                egui::ScrollArea::vertical().max_height(340.0).show(ui, |ui| {
                    if matches.is_empty() {
                        ui.label(RichText::new("No command matches.").color(theme::muted()));
                    }
                    for (i, action) in matches.iter().enumerate() {
                        let (glyph, name) = action.info();
                        let enabled = self.enabled(*action);
                        let (row, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), theme::HIT + 2.0), Sense::click());
                        if i == palette.index {
                            ui.painter().rect_filled(row, theme::RADIUS, theme::accent().gamma_multiply(0.30));
                            if up || down {
                                ui.scroll_to_rect(row, None);
                            }
                        } else if response.hovered() {
                            ui.painter().rect_filled(row, theme::RADIUS, theme::hover());
                        }
                        let color = if enabled { theme::text() } else { theme::faint() };
                        ui.painter().text(row.left_center() + egui::vec2(10.0, 0.0), Align2::LEFT_CENTER, glyph, FontId::proportional(15.0), if enabled { theme::muted() } else { theme::faint() });
                        ui.painter().text(row.left_center() + egui::vec2(36.0, 0.0), Align2::LEFT_CENTER, name, FontId::proportional(13.5), color);
                        if let Some(s) = action.shortcut() {
                            ui.painter().text(row.right_center() - egui::vec2(10.0, 0.0), Align2::RIGHT_CENTER, ui.ctx().format_shortcut(&s), FontId::proportional(12.0), theme::faint());
                        }
                        if response.clicked() {
                            chosen = Some(*action);
                        }
                    }
                });
            });
        });
        if enter {
            chosen = matches.get(palette.index).copied();
        }
        if ctx.input(|i| i.pointer.any_pressed()) && !area.response.contains_pointer() {
            close = true;
        }
        match chosen {
            Some(action) if self.enabled(action) => self.pending.push(action),
            Some(_) => {
                self.palette = Some(palette); // not available right now: stay open
            }
            None if !close => self.palette = Some(palette),
            None => {}
        }
    }

    /// Scripted states used to render screenshots of the interface for review.
    /// For pictures: a drawing of the part on screen, or a sheet drawn on by hand.
    fn demo_drawing(&mut self, name: &str) {
        // A drawing of the part on screen: saved first, since views are made from files.
        let dir = std::env::temp_dir().join("sprocky-drawing-demo");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        self.engine.apply(Command::Save { path: dir.join("bracket.sprocky.json").to_string_lossy().into_owned() });
        let mut doc = if name == "draft" { crate::drawing_ui::DrawingDoc::new(dir.clone()) } else { crate::drawing_ui::DrawingDoc::of_file(dir.clone(), "bracket.sprocky.json", "Bracket") };
        doc.drawing.title = sprocky_core::drawing::Title { title: if name == "draft" { "Gasket" } else { "Bracket" }.into(), number: "SP-0001".into(), drawn_by: "N. Ando".into(), date: "2026-12-27".into(), material: "PLA".into() };
        if name == "draft" {
            // Drawn straight onto the sheet: a flange outline with its bolt circle.
            let mut draw = vec![serde_json::json!({"type": "circle", "center": [210, 165], "radius": 60}), serde_json::json!({"type": "circle", "center": [210, 165], "radius": 28}), serde_json::json!({"type": "circle", "center": [210, 165], "radius": 45, "pen": "centre"})];
            for k in 0..6 {
                let a = (k as f64 * 60.0).to_radians();
                draw.push(serde_json::json!({"type": "circle", "center": [210.0 + 45.0 * a.cos(), 165.0 + 45.0 * a.sin()], "radius": 4.5}));
            }
            draw.push(serde_json::json!({"type": "line", "a": [140, 165], "b": [280, 165], "pen": "centre"}));
            draw.push(serde_json::json!({"type": "line", "a": [210, 95], "b": [210, 235], "pen": "centre"}));
            draw.push(serde_json::json!({"type": "text", "at": [300, 230], "text": "6 holes Ø9 equally spaced"}));
            let _ = doc.agent(&serde_json::json!({"sheet": {"size": "A3"}, "draw": draw, "dimensions": [
                {"a": [210, 165, 0], "b": [252.42641, 207.42641, 0], "kind": "diameter", "offset": 14},
                {"a": [210, 165, 0], "b": [190.20101, 145.20101, 0], "kind": "diameter", "offset": 50},
                {"a": [150, 165, 0], "b": [270, 165, 0], "kind": "horizontal", "offset": -75}],
                "notes": [{"at": [20, 280], "text": "Gasket, 2 mm sheet\nAll dimensions in mm"}]}));
            doc.tool = crate::drawing_ui::Tool::Line;
            self.ribbon = Ribbon::Draft;
        } else {
            doc.overall_dimensions("front");
            doc.overall_dimensions("top");
            // Four holes the same: say so once, with their fit.
            if let Some(d) = doc.drawing.dimensions.last_mut().filter(|d| d.kind == sprocky_core::drawing::DimKind::Diameter) {
                d.prefix = "4×".into();
                d.fit = "H7".into();
            }
            let made = doc.agent(&serde_json::json!({"notes": [{"at": [20, 280], "text": "All dimensions in mm\nBreak sharp edges"}],
                "views": [{"id": "section", "of": "bracket", "look": "right", "at": [100, 100], "scale": 1, "hidden": false, "cut": std::env::var("SPROCKY_CUT").ok().and_then(|c| c.parse::<f64>().ok()).unwrap_or(12.0)},
        {"id": "detail", "of": "bracket", "look": "top", "at": [325, 105], "scale": 4, "hidden": true, "detail": {"at": [22, 0, -14], "radius": 7}}]}));
            if let Err(why) = &made {
                eprintln!("drawing demo: {why}");
            }
            self.ribbon = Ribbon::Drawing;
        }
        if let Ok(out) = std::env::var("SPROCKY_DRAWING_OUT") {
            for kind in ["pdf", "dxf", "svg", "png"] {
                let _ = doc.write(std::path::Path::new(&format!("{out}.{kind}")));
            }
        }
        self.project = Some(dir);
        self.new_tab();
        self.drawing = Some(doc);
        self.refresh_mesh();
    }

    fn load_demo(&mut self, name: &str) {
        // A part of one's own for the pictures: a file of commands, run before anything else.
        if let Some(commands) = std::env::var_os("SPROCKY_DEMO_PART").and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<Vec<Command>>(&t).ok()) {
            self.exec(Command::Clear);
            for command in commands {
                self.exec(command);
            }
            self.modified = false;
            self.fit(Some(iso_rotation()));
            match name {
                "chat" | "chattable" => self.chat.demo(false),
                "ghost" => {
                    // The last two features, as if the assistant had just made them.
                    let ids: Vec<String> = self.engine.features().iter().map(|f| f.id.clone()).collect();
                    let from = ids.len().saturating_sub(6);
                    self.review_base = self.engine.render_mesh_before(&ids[from], 0.05).and_then(Result::ok);
                    self.chat.demo(false);
                    self.refresh_mesh();
                }
                "wireframe" => self.display = Display::Wireframe,
                "hidden" => self.display = Display::HiddenRemoved,
                "dark" => {}
                "drawing" | "draft" => self.demo_drawing(name),
                _ => self.selected = self.engine.features().last().map(|f| f.id.clone()),
            }
            self.camera.finish_animation();
            return;
        }
        let send = |app: &mut Self, json: &str| {
            let command: Command = serde_json::from_str(json).expect("demo command");
            app.exec(command);
        };
        let sketch_json = r#"{"points":[{"id":1,"at":[0,0]},{"id":2,"at":[60,0]},{"id":3,"at":[60,40]},{"id":4,"at":[0,40]},{"id":5,"at":[20,20]},{"id":6,"at":[44,22]}],
            "curves":[{"id":1,"type":"line","a":1,"b":2},{"id":2,"type":"line","a":2,"b":3},{"id":3,"type":"line","a":3,"b":4},{"id":4,"type":"line","a":4,"b":1},{"id":5,"type":"circle","center":5,"radius":7},{"id":6,"type":"circle","center":6,"radius":5}],
            "constraints":[{"id":1,"type":"coincident","a":1,"b":0},{"id":2,"type":"horizontal","line":1},{"id":3,"type":"vertical","line":2},{"id":4,"type":"horizontal","line":3},{"id":5,"type":"vertical","line":4},
                {"id":6,"type":"distance","a":1,"b":2,"value":60},{"id":7,"type":"distance","a":2,"b":3,"value":40},{"id":8,"type":"diameter","circle":5,"value":14},
                {"id":9,"type":"point_line_distance","point":5,"line":4,"value":20},{"id":10,"type":"point_line_distance","point":5,"line":1,"value":20}]}"#;
        if name != "empty" {
            send(self, &format!(r#"{{"cmd":"add","feature":{{"id":"Sketch1","type":"sketch","plane":"xy","geometry":{sketch_json}}}}}"#));
            send(self, r#"{"cmd":"add","feature":{"id":"Extrude1","type":"extrude","sketch":"Sketch1","extent":{"type":"blind","distance":12}}}"#);
            send(self, r#"{"cmd":"add","feature":{"id":"Sketch2","type":"sketch","plane":{"offset":{"plane":"xy","distance":12}},"geometry":{"points":[{"id":1,"at":[8,30]},{"id":2,"at":[30,30]},{"id":3,"at":[30,36]},{"id":4,"at":[8,36]}],"curves":[{"id":1,"type":"line","a":1,"b":2},{"id":2,"type":"line","a":2,"b":3},{"id":3,"type":"line","a":3,"b":4},{"id":4,"type":"line","a":4,"b":1}]}}}"#);
            send(self, r#"{"cmd":"add","feature":{"id":"Cut1","type":"extrude","sketch":"Sketch2","op":"cut","reverse":true,"extent":{"type":"blind","distance":5}}}"#);
        }
        self.modified = false;
        self.toasts.clear();
        self.fit(Some(iso_rotation()));
        match name {
            "empty" => self.tree_hover_plane = None,
            "wireframe" => self.display = Display::Wireframe,
            "hidden" => self.display = Display::HiddenRemoved,
            "styles" => self.display_open = true,
            "tabs" => {
                self.project = Some(std::env::current_dir().unwrap_or_default().join("examples"));
                self.new_tab();
                self.modified = true;
                self.new_tab();
                self.switch_tab(0);
            }
            "assembly" | "assembled" => {
                // Two parts saved to a folder, put together and half mated, for a picture.
                let dir = std::env::temp_dir().join("sprocky-assembly-demo");
                let _ = std::fs::create_dir_all(&dir);
                let plate = dir.join("plate.sprocky.json");
                self.exec(Command::Save { path: plate.to_string_lossy().into_owned() });
                let mut pin = Engine::new(OcctKernel);
                for json in [r#"{"cmd":"add","feature":{"id":"s","type":"sketch","plane":"xy","profiles":[{"outer":{"type":"circle","center":[0,0],"radius":4}}]}}"#, r#"{"cmd":"add","feature":{"id":"e","type":"extrude","sketch":"s","extent":{"type":"blind","distance":30},"op":"add"}}"#] {
                    pin.apply(serde_json::from_str(json).expect("valid"));
                }
                let pin_file = dir.join("pin.sprocky.json");
                pin.apply(Command::Save { path: pin_file.to_string_lossy().into_owned() });
                self.modified = false;
                self.project = Some(dir.clone());
                self.run(Action::NewAssembly);
                if let Some(doc) = &mut self.assembly {
                    doc.add_part(&plate);
                    doc.add_part(&pin_file);
                }
                self.refresh_mesh();
                self.fit(Some(iso_rotation()));
                self.assembly_demo = true;
            }
            "motion" | "moving" | "exploded" => {
                // A crank, a rod and a slider on a base: a mechanism to set in motion and to pull apart.
                let dir = std::env::temp_dir().join("sprocky-motion-demo");
                let _ = std::fs::create_dir_all(&dir);
                let part = |name: &str, outline: &str, depth: f64| {
                    let mut engine = Engine::new(OcctKernel);
                    engine.apply(serde_json::from_str(&format!(r#"{{"cmd":"add","feature":{{"id":"s","type":"sketch","plane":"xy","profiles":[{outline}]}}}}"#)).expect("valid"));
                    engine.apply(serde_json::from_str(&format!(r#"{{"cmd":"add","feature":{{"id":"e","type":"extrude","sketch":"s","extent":{{"type":"blind","distance":{depth}}},"op":"add"}}}}"#)).expect("valid"));
                    engine.apply(Command::Save { path: dir.join(format!("{name}.sprocky.json")).to_string_lossy().into_owned() });
                };
                part("base", r#"{"outer":{"type":"rect","min":[0,0],"max":[120,60]},"holes":[{"type":"circle","center":[20,30],"radius":4}]}"#, 8.0);
                part("crank", r#"{"outer":{"type":"circle","center":[0,0],"radius":16},"holes":[{"type":"circle","center":[0,0],"radius":4},{"type":"circle","center":[10,0],"radius":3}]}"#, 6.0);
                part("rod", r#"{"outer":{"type":"rect","min":[0,-5],"max":[50,5]},"holes":[{"type":"circle","center":[5,0],"radius":3},{"type":"circle","center":[45,0],"radius":3}]}"#, 5.0);
                part("slider", r#"{"outer":{"type":"rect","min":[-10,-8],"max":[10,8]},"holes":[{"type":"circle","center":[0,0],"radius":3}]}"#, 8.0);
                self.project = Some(dir.clone());
                self.run(Action::NewAssembly);
                if let Some(doc) = &mut self.assembly {
                    let axis = |x: f64, y: f64| serde_json::json!({"type": "axis", "at": [x, y, 0], "direction": [0, 0, 1]});
                    let face = |z: f64, up: f64| serde_json::json!({"type": "plane", "at": [1, 1, z], "normal": [0, 0, up]});
                    let mate = |kind: &str, a: (&str, serde_json::Value), b: (&str, serde_json::Value)| serde_json::json!({"type": kind, "a": {"part": a.0, "place": a.1}, "b": {"part": b.0, "place": b.1}});
                    let made = doc.agent(&serde_json::json!({"add_parts": ["base", "crank", "rod", "slider"], "mates": [
                        mate("concentric", ("base", axis(20.0, 30.0)), ("crank", axis(0.0, 0.0))),
                        mate("coincident", ("base", face(8.0, 1.0)), ("crank", serde_json::json!({"type": "plane", "at": [12, 8, 0], "normal": [0, 0, -1]}))),
                        mate("concentric", ("crank", axis(10.0, 0.0)), ("rod", axis(5.0, 0.0))),
                        mate("coincident", ("crank", serde_json::json!({"type": "plane", "at": [0, 10, 6], "normal": [0, 0, 1]})), ("rod", face(0.0, -1.0))),
                        mate("concentric", ("rod", axis(45.0, 0.0)), ("slider", axis(0.0, 0.0))),
                        mate("coincident", ("rod", face(5.0, 1.0)), ("slider", serde_json::json!({"type": "plane", "at": [8, 6, 0], "normal": [0, 0, -1]}))),
                        mate("coincident", ("base", serde_json::json!({"type": "axis", "at": [20, 30, 19], "direction": [1, 0, 0]})), ("slider", serde_json::json!({"type": "point", "at": [0, 0, 0]}))),
                        mate("parallel", ("base", serde_json::json!({"type": "plane", "at": [0, 0, 0], "normal": [0, 1, 0]})), ("slider", serde_json::json!({"type": "plane", "at": [0, 8, 0], "normal": [0, 1, 0]}))),
                    ], "drive": {"part": "crank", "at": [0, 0, 0], "direction": [0, 0, 1], "from": 0, "to": 360}}));
                    if let Err(why) = &made {
                        eprintln!("motion demo: {why}");
                    }
                    self.ribbon_seen = (true, false);
                    self.ribbon = if name == "exploded" { Ribbon::Assembly } else { Ribbon::Motion };
                    match name {
                        "motion" => {
                            // For a run of pictures: SPROCKY_ANGLE says where in its turn the mechanism is.
                            let at = std::env::var("SPROCKY_ANGLE").ok().and_then(|a| a.parse().ok()).unwrap_or(70.0);
                            doc.sweep(36);
                            doc.move_to(at);
                        }
                        "moving" => doc.play(),
                        _ => doc.explode = std::env::var("SPROCKY_EXPLODE").ok().and_then(|a| a.parse().ok()).unwrap_or(1.0),
                    }
                }
                self.modified = false;
                // The panel's lower sections are what this picture is for: leave the project's file list out of it.
                self.project = None;
                self.refresh_mesh();
                self.fit(Some(iso_rotation()));
            }
            "drawing" | "draft" => self.demo_drawing(name),
            "partslist" => {
                // The mechanism of the motion pictures, saved and drawn pulled apart with its parts numbered.
                self.load_demo("exploded");
                let dir = std::env::temp_dir().join("sprocky-motion-demo");
                if let Some(doc) = &self.assembly {
                    let _ = doc.save(&dir.join("mechanism.assembly.json"));
                }
                self.path = Some(dir.join("mechanism.assembly.json"));
                self.modified = false;
                let mut doc = crate::drawing_ui::DrawingDoc::new(dir.clone());
                doc.drawing.title = sprocky_core::drawing::Title { title: "Crank and slider".into(), number: "SP-0100".into(), drawn_by: "N. Ando".into(), date: "2026-12-27".into(), material: String::new() };
                let made = doc.agent(&serde_json::json!({"views": [
                    {"id": "apart", "of": "mechanism", "look": "iso", "at": [150, 170], "scale": 1, "hidden": false, "exploded": 1.0},
                    {"id": "together", "of": "mechanism", "look": "top", "at": [330, 110], "scale": 1, "hidden": true},
                    {"id": "side", "of": "mechanism", "look": "front", "at": [330, 195], "scale": 1, "hidden": true}],
                    "balloon_every_part_of": "apart", "parts_list": true}));
                if let Err(why) = &made {
                    eprintln!("parts list demo: {why}");
                }
                if let Ok(out) = std::env::var("SPROCKY_DRAWING_OUT") {
                    let _ = doc.write(std::path::Path::new(&format!("{out}.pdf")));
                }
                self.new_tab();
                self.project = Some(dir);
                self.drawing = Some(doc);
                self.ribbon = Ribbon::Drawing;
                self.refresh_mesh();
            }
            "split" => {
                // Three parts open, each drawn once so it has a picture, then shown side by side.
                self.split_demo = 1;
            }
            "hole" => {
                self.selected_face = self.faces.pick(Vec3::new(30.0, 20.0, 50.0), Vec3::NEG_Z).map(|hit| hit.0);
                self.add_hole();
                if let Some(FeatureKind::Hole { centers, counterbore, .. }) = self.editing.as_mut().map(|e| &mut e.draft.kind) {
                    *centers = vec![[10.0, 8.0], [50.0, 8.0], [30.0, 32.0]];
                    *counterbore = Some(sprocky_core::Counterbore { diameter: 10.0, depth: 5.7 });
                }
                self.apply_draft();
            }
            "measure" => {
                self.selected_edges = self.edges.find([0.0, 20.0, 12.0]).into_iter().chain(self.edges.find([60.0, 20.0, 12.0])).collect();
            }
            "chat" | "chattable" => self.chat.demo(false),
            "chatsettings" => self.chat.demo(true),
            "chatempty" => self.chat.toggle(),
            "cut" => {
                self.selected = Some("Cut1".into());
                self.exec(Command::Delete { id: "Cut1".into() });
                self.last_distance = Some(4.0);
                self.add_extrude(Op::Cut);
            }
            "curves" => {
                self.exec(Command::Clear);
                self.start_sketch(None, Plane::Xy, SketchGeometry::default());
                if let Some(s) = &mut self.sketch {
                    s.demo_curves();
                }
                self.fit(Some(Quat::IDENTITY));
                self.modified = false;
            }
            "repeat" => {
                self.selected = Some("Cut1".into());
                self.add_repeat(Action::FeatureLinear);
                if let Some(FeatureKind::LinearPattern { spacing, count, .. }) = self.editing.as_mut().map(|e| &mut e.draft.kind) {
                    (*spacing, *count) = (9.0, 4);
                }
                self.apply_draft();
            }
            "revolve" => {
                self.exec(Command::Clear);
                // A stepped outline beside a centerline along Y.
                let sketch = r#"{"cmd":"add","feature":{"id":"Sketch1","type":"sketch","plane":"xy","geometry":{
                    "points":[{"id":1,"at":[6,0]},{"id":2,"at":[22,0]},{"id":3,"at":[22,8]},{"id":4,"at":[12,8]},{"id":5,"at":[12,30]},{"id":6,"at":[6,30]},{"id":7,"at":[0,36]}],
                    "curves":[{"id":1,"type":"line","a":1,"b":2},{"id":2,"type":"line","a":2,"b":3},{"id":3,"type":"line","a":3,"b":4},{"id":4,"type":"line","a":4,"b":5},
                              {"id":5,"type":"line","a":5,"b":6},{"id":6,"type":"line","a":6,"b":1},{"id":7,"type":"line","a":0,"b":7,"construction":true}]}}}"#;
                if let Ok(command) = serde_json::from_str::<Command>(sketch) {
                    self.exec(command);
                }
                self.add_revolve();
                if let Some(FeatureKind::Revolve { angle, .. }) = self.editing.as_mut().map(|e| &mut e.draft.kind) {
                    *angle = 270.0;
                }
                self.apply_draft();
                self.fit(Some(iso_rotation()));
            }
            "shell" => {
                self.selected_face = self.faces.pick(Vec3::new(30.0, 100.0, 6.0), -Vec3::Y).map(|h| h.0);
                self.add_shell();
            }
            "edges" | "fillet3d" => {
                // The four upright corners of the plate.
                self.selected = None;
                for corner in [[0.0, 0.0, 6.0], [60.0, 0.0, 6.0], [60.0, 40.0, 6.0], [0.0, 40.0, 6.0]] {
                    if let Some(id) = self.edges.find(corner) {
                        self.selected_edges.push(id);
                    }
                }
                if name == "fillet3d" {
                    self.add_blend(true);
                    if let Some(FeatureKind::Fillet { radius, .. }) = self.editing.as_mut().map(|e| &mut e.draft.kind) {
                        *radius = 6.0;
                    }
                    self.apply_draft();
                }
            }
            "upto" => {
                self.selected = Some("Cut1".into());
                self.edit_selected();
                if let Some(FeatureKind::Extrude { extent, .. }) = self.editing.as_mut().map(|e| &mut e.draft.kind) {
                    *extent = Extent::UpTo { point: [0.0, 0.0, 2.0], normal: [0.0, 0.0, 1.0] };
                }
                self.apply_draft();
            }
            "face" => {
                self.selected = None;
                self.expanded.insert("Cut1".into());
                self.selected_face = self.faces.pick(Vec3::new(30.0, 20.0, 100.0), -Vec3::Z).map(|h| h.0);
                self.scene_dirty = true;
            }
            "facesketch" => {
                let plane = self.faces.pick(Vec3::new(30.0, 20.0, 100.0), -Vec3::Z).and_then(|h| self.faces.sketch_plane(h.0));
                if let Some(plane) = plane {
                    self.start_sketch(None, plane, SketchGeometry::default());
                }
                if let Some(s) = &mut self.sketch {
                    s.demo_face_sketch();
                }
            }
            "dim" | "pattern" => {
                self.exec(Command::Clear);
                self.start_sketch(None, Plane::Xy, SketchGeometry::default());
                if let Some(s) = &mut self.sketch {
                    s.demo_shapes();
                    if name == "dim" {
                        s.demo_edit_dimension();
                    } else {
                        s.demo_pattern();
                    }
                }
                self.fit(Some(Quat::IDENTITY));
                self.modified = false;
            }
            "pick" => {
                self.selected = None;
                self.plane_pick = true;
            }
            "shapes" => {
                self.exec(Command::Clear);
                self.start_sketch(None, Plane::Xy, SketchGeometry::default());
                if let Some(s) = &mut self.sketch {
                    s.demo_shapes();
                }
                self.fit(Some(Quat::IDENTITY));
                self.modified = false;
            }
            "sketch" => {
                self.selected = Some("Sketch1".into());
                self.edit_selected();
                if let Some(s) = &mut self.sketch {
                    s.selection = vec![crate::sketch_ui::Pick::Curve(6)];
                }
            }
            "edit" => {
                self.selected = Some("Cut1".into());
                self.edit_selected();
            }
            "palette" => self.palette = Some(Palette { query: "sk".into(), index: 0, focus: true }),
            _ => self.selected = Some("Extrude1".into()),
        }
        self.camera.finish_animation();
    }
}

/// An explicit profile loop as a closed polyline (arcs are drawn through their middle point).
fn loop_outline(l: &Loop) -> Vec<[f64; 2]> {
    match l {
        Loop::Rect { min, max } => vec![*min, [max[0], min[1]], *max, [min[0], max[1]], *min],
        Loop::Circle { center, radius } => (0..=72).map(|k| (k as f64 / 72.0 * std::f64::consts::TAU).sin_cos()).map(|(s, c)| [center[0] + radius * c, center[1] + radius * s]).collect(),
        Loop::Polygon { points } | Loop::Spline { points } => points.iter().copied().chain(points.first().copied()).collect(),
        Loop::Path { start, segments } => {
            let mut out = vec![*start];
            for segment in segments {
                match segment {
                    Segment::Line { to } => out.push(*to),
                    Segment::Arc { via, to } => out.extend([*via, *to]),
                    Segment::Spline { through, to } => {
                        out.extend(through.iter().copied());
                        out.push(*to);
                    }
                }
            }
            out.push(*start);
            out
        }
    }
}

/// A toolbar button: an icon above a short name, the same size as its neighbours.
pub(crate) fn bar_button(ui: &mut egui::Ui, glyph: &str, label: Option<&str>, active: bool, enabled: bool, tint: Option<Color32>) -> egui::Response {
    let size = egui::vec2(if label.is_some() { 56.0 } else { 36.0 }, 48.0);
    let (rect, response) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, theme::RADIUS, theme::accent_wash());
    } else if enabled && response.hovered() {
        painter.rect_filled(rect, theme::RADIUS, theme::hover());
    }
    let ink = if !enabled { theme::faint() } else { tint.unwrap_or(if active { theme::accent() } else { theme::text() }) };
    match label {
        Some(label) => {
            painter.text(rect.center_top() + egui::vec2(0.0, 17.0), Align2::CENTER_CENTER, glyph, FontId::proportional(20.0), ink);
            painter.text(rect.center_bottom() - egui::vec2(0.0, 10.0), Align2::CENTER_CENTER, label, FontId::proportional(10.5), if enabled { theme::text() } else { theme::faint() });
        }
        None => drop(painter.text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(20.0), ink)),
    }
    response
}

/// The sets of tools the bar can show, one at a time, as tabs along its top.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ribbon {
    Solid,
    Sketch,
    Assembly,
    Motion,
    View,
    /// A drawing: views, dimensions and notes on a sheet.
    Drawing,
    /// A drawing: lines and circles put straight onto the sheet.
    Draft,
}

impl Ribbon {
    /// The tabs a part has, or an assembly.
    fn for_document(assembly: bool, drawing: bool) -> &'static [Ribbon] {
        if drawing {
            &[Ribbon::Drawing, Ribbon::Draft]
        } else if assembly {
            &[Ribbon::Assembly, Ribbon::Motion, Ribbon::View]
        } else {
            &[Ribbon::Solid, Ribbon::Sketch, Ribbon::View]
        }
    }

    fn name(self) -> &'static str {
        match self {
            Ribbon::Solid => "Solid",
            Ribbon::Sketch => "Sketch",
            Ribbon::Assembly => "Assembly",
            Ribbon::Motion => "Motion",
            Ribbon::View => "View",
            Ribbon::Drawing => "Drawing",
            Ribbon::Draft => "Draft",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Ribbon::Solid => "Make and shape the solid: extrude, cut, round, pattern",
            Ribbon::Sketch => "Draw and dimension a sketch",
            Ribbon::Assembly => "Bring parts in and join them",
            Ribbon::Motion => "Set the mechanism in motion and check it",
            Ribbon::View => "Where the model is seen from and how it is drawn",
            Ribbon::Drawing => "Views of parts on the sheet, dimensions, notes, and writing it out",
            Ribbon::Draft => "Draw straight onto the sheet",
        }
    }
}

/// A thin vertical rule between groups of toolbar buttons.
pub(crate) fn bar_rule(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(9.0, 36.0), Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, theme::border()));
}

impl eframe::App for App {
    fn on_exit(&mut self) {
        self.chat.close();
    }

    /// Screenshot mode runs without a window manager, so nothing ever gives the window
    /// the keyboard: say it has it, so focused fields are drawn as they would be.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if self.shot.is_some() {
            raw_input.focused = true;
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.guarded_frame(ui);
    }
}

impl App {
    /// Draw a frame. If something in it fails in a way nobody expected, the failure is shown and the next frame is tried:
    /// the window stays, with the work in it.
    fn guarded_frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if self.crash_streak >= 3 {
            // It fails every time it is drawn. Stop trying, and leave a way out that loses nothing.
            self.stuck_screen(ui);
        } else if sprocky_core::crash::guard(|| self.frame(ui)).is_err() {
            self.crash_streak += 1;
            ctx.request_repaint();
        } else {
            self.crash_streak = 0;
        }
        // Whatever was caught this frame, here or under a command, is shown.
        for crash in sprocky_core::crash::reported() {
            self.crashed(crash);
        }
        self.report_window(&ctx);
    }

    /// Note an unexpected error: keep a copy of the work, and get the report ready to show.
    fn crashed(&mut self, crash: sprocky_core::crash::Crash) {
        if let Some(open) = self.report.as_mut().filter(|r| r.crash.message == crash.message) {
            open.times += 1;
            return;
        }
        // A copy of what is open, somewhere it cannot overwrite anything.
        let recovery = sprocky_core::crash::guard(|| {
            let dir = theme::config_dir()?.join("recovery");
            std::fs::create_dir_all(&dir).ok()?;
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let name = self.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| if self.drawing.is_some() { "untitled.drawing.json".into() } else if self.assembly.is_some() { "untitled.assembly.json".into() } else { "untitled.sprocky.json".into() });
            let file = dir.join(format!("{stamp}-{name}"));
            match &self.assembly {
                _ if self.drawing.is_some() => self.drawing.as_ref()?.save(&file).ok()?,
                Some(doc) => doc.save(&file).ok()?,
                None if self.engine.features().is_empty() => return None,
                None => std::fs::write(&file, serde_json::to_string_pretty(&self.engine.document()).ok()?).ok()?,
            }
            Some(file)
        })
        .ok()
        .flatten();
        let _ = sprocky_core::crash::reported();
        let mut context = vec![match &self.assembly {
            _ if self.drawing.is_some() => {
                let d = &self.drawing.as_ref().expect("checked").drawing;
                format!("A drawing with {} views, {} dimensions and {} drawn lines", d.views.len(), d.dimensions.len(), d.draft.len())
            }
            Some(doc) => format!("An assembly with {} parts and {} mates{}", doc.assembly.parts.len(), doc.assembly.mates.len(), if doc.assembly.drive.is_some() { ", with a drive" } else { "" }),
            None => format!("A part with {} features{}", self.engine.features().len(), if self.sketch.is_some() { ", in a sketch" } else { "" }),
        }];
        context.push(format!("{} open, display {:?}{}", if self.tabs.len() == 1 { "1 tab".to_string() } else { format!("{} tabs", self.tabs.len()) }, self.display, if self.section.is_some() { ", section view on" } else { "" }));
        let working = self.chat.working();
        if working {
            context.push(format!("The assistant ({}) was working", self.chat.assistant_name()));
        }
        let asked = self.chat.last_request().filter(|_| working);
        let report = crate::report::Report::new(crash, &self.recent, asked, context, recovery);
        // For whoever started it from a terminal, the same report there.
        eprintln!("\n{}\n\n{}", report.title(), report.body());
        self.report = Some(report);
    }

    /// The window that says what happened and offers to report it.
    fn report_window(&mut self, ctx: &egui::Context) {
        let Some(mut report) = self.report.take() else { return };
        let mut keep = true;
        let mut close = false;
        egui::Window::new(format!("{}  Something went wrong", icon::WARNING)).open(&mut keep).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).default_width(560.0).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.add(egui::Label::new(RichText::new("SprockyCAD hit an error it did not expect. It is still running, and your work is still open.").color(theme::text())).wrap());
            egui::Frame::new().fill(theme::hover()).corner_radius(6).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(RichText::new(report.crash.message.trim()).monospace().size(12.5).color(theme::bad())).wrap());
                let mut where_ = report.crash.place.clone();
                if report.times > 1 {
                    where_.push_str(&format!("  ·  {} times", report.times));
                }
                if !where_.is_empty() {
                    ui.label(RichText::new(where_).size(11.5).color(theme::faint()));
                }
            });
            if let Some(file) = &report.recovery {
                ui.add(egui::Label::new(RichText::new(format!("{}  To be safe, a copy of what is open was saved to {}", icon::FLOPPY_DISK, sprocky_core::crash::tidy(&file.to_string_lossy()))).size(12.0).color(theme::muted())).wrap());
            }
            ui.separator();
            ui.label(RichText::new("Report it").strong());
            ui.add(egui::Label::new(RichText::new("What were you doing? This is the most useful part. Change it as you like: it goes in the report as written.").size(12.0).color(theme::muted())).wrap());
            ui.add(egui::TextEdit::multiline(&mut report.doing).desired_rows(5).desired_width(f32::INFINITY).hint_text("What you did, or asked for, just before this"));
            let build = crate::report::build();
            ui.label(RichText::new(format!("SprockyCAD {}  ·  channel {}  ·  commit {}  ·  {}", build.version, build.channel, build.commit, build.target)).size(11.5).color(theme::faint()));
            ui.checkbox(&mut report.details, "Show the whole report");
            if report.details {
                egui::Frame::new().fill(theme::hover()).corner_radius(6).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(format!("{}\n\n{}", report.title(), report.body())).monospace().size(11.5).color(theme::text())).wrap().selectable(true));
                    });
                });
            }
            ui.add(egui::Label::new(RichText::new("Nothing is sent from here. The button opens the report in your browser as a new issue on GitHub, for you to read and submit. It holds the text above and nothing of your model or files.").size(11.5).color(theme::faint())).wrap());
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(RichText::new(format!("{}  Open as an issue on GitHub", icon::GITHUB_LOGO)).color(theme::on_accent())).fill(theme::accent())).clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(report.url()));
                }
                if ui.button(format!("{}  {}", icon::COPY, if report.copied { "Copied" } else { "Copy the report" })).clicked() {
                    ctx.copy_text(format!("{}\n\n{}", report.title(), report.body()));
                    report.copied = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui.button("Close").clicked();
                });
            });
        });
        if keep && !close {
            self.report = Some(report);
        } else if self.crash_streak >= 3 {
            // Closed while the window could not be drawn: try drawing it again.
            self.crash_streak = 0;
        }
    }

    /// Shown in place of the window's contents when they fail every time they are drawn.
    fn stuck_screen(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.3);
                ui.label(RichText::new(icon::WARNING).size(34.0).color(theme::bad()));
                ui.label(RichText::new("The window could not be drawn").size(18.0));
                ui.add_space(6.0);
                ui.label(RichText::new("The same error came back each time. Your work is still in memory, and a copy was saved.").color(theme::muted()));
                ui.add_space(12.0);
                if ui.button("Try again").clicked() {
                    self.crash_streak = 0;
                }
                if ui.button("Save and try again").on_hover_text("Saves the document on screen where it already lives, if it has a file").clicked() {
                    let _ = sprocky_core::crash::guard(|| self.run(Action::Save));
                    self.crash_streak = 0;
                }
            });
        });
    }

    fn frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.now = ctx.input(|i| i.time);
        self.frames += 1;
        // For trying the safety net: one frame that fails.
        if self.frames == 7 && std::env::var("SPROCKY_DEMO").as_deref() == Ok("crash") {
            self.recent = vec!["Sketch".into(), "Extrude".into(), "Fillet".into()];
            panic!("a deliberate failure, to try the safety net");
        }
        // For pictures: SPROCKY_STYLE picks the display style.
        if self.shot.is_some() && self.frames == 6 {
            match std::env::var("SPROCKY_STYLE").as_deref() {
                Ok("wireframe") => self.display = Display::Wireframe,
                Ok("hidden") => self.display = Display::HiddenRemoved,
                Ok("section") => self.section = Some(Section { axis: 0, flip: false, at: -0.35 }),
                _ => {}
            }
            self.scene_dirty = true;
        }
        if self.assembly_demo && self.frames == 4 {
            // Click the rim of a hole in the plate, then the rim of the pin, as a person would.
            let rims: Vec<u32> = (0..2000u32).filter(|e| self.edges.lines(*e).count() >= 8).collect();
            let far = self.assembly.as_ref().map_or(0.0, |d| d.assembly.parts.get(1).map_or(0.0, |p| p.position[0])) as f32;
            let on_pin = |e: &u32| self.edges.lines(*e).next().is_some_and(|l| l.0.x > far - 10.0);
            if let (Some(hole), Some(pin)) = (rims.iter().find(|e| !on_pin(e)), rims.iter().find(|e| on_pin(e))) {
                self.selected_edges = vec![*hole];
                if let Some(doc) = &mut self.assembly {
                    doc.follow_selection(&self.faces, &self.edges, None, &[*hole]);
                }
                self.selected_edges = vec![*hole, *pin];
            }
            if self.demo.as_deref() == Some("assembled") {
                // Go on to add the mate, and seat the pin's end on the plate's back face.
                if let Some(doc) = &mut self.assembly {
                    doc.follow_selection(&self.faces, &self.edges, None, &self.selected_edges.clone());
                    doc.accept_offer();
                }
                self.refresh_mesh();
                self.fit(Some(iso_rotation()));
            }
            self.scene_dirty = true;
        }
        if self.split_demo > 0 {
            // Each part has to be on screen for a frame before it has a picture to show beside the others.
            match self.frames {
                4 => {
                    self.new_tab();
                    self.load_demo("fillet3d");
                    if let Some(edit) = self.editing.take() {
                        self.engine.squash_undo(edit.checkpoint);
                    }
                }
                6 => {
                    self.switch_tab(0);
                    self.split = true;
                }
                _ => {}
            }
            self.scene_dirty = true;
        }
        if self.frames == 1 {
            if let Some(name) = self.demo.clone() {
                self.load_demo(&name);
            }
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("{} — SprockyCAD", self.title())));
        self.shortcuts(&ctx);

        let bar = egui::Frame::new().fill(theme::panel()).inner_margin(egui::Margin::symmetric(8, 0));
        egui::Panel::top("top bar").exact_size(theme::TOP_BAR).frame(bar).show(ui, |ui| self.top_bar(ui));
        egui::Panel::top("tabs").exact_size(30.0).frame(egui::Frame::new().fill(theme::panel()).inner_margin(egui::Margin::symmetric(8, 0))).show(ui, |ui| self.tab_bar(ui));
        egui::Panel::bottom("status bar").exact_size(theme::STATUS_BAR).frame(bar).show(ui, |ui| self.status_bar(ui));
        egui::Panel::left("feature tree").exact_size(theme::SIDE_PANEL).resizable(false).frame(egui::Frame::new().fill(theme::panel())).show(ui, |ui| self.feature_tree(ui));
        // Agents' changes arrive here; they wait while the person is in the middle of an edit of their own.
        // In an assembly, each click on a face or edge is a candidate for a mate.
        if let Some(doc) = &mut self.assembly {
            doc.follow_selection(&self.faces, &self.edges, self.selected_face, &self.selected_edges);
        }
        self.chat.in_assembly = self.assembly.is_some();
        self.chat.in_drawing = self.drawing.is_some();
        {
            let facts = self.tab_facts();
            let on_screen = facts.iter().find(|f| f.4).map(|f| format!("“{}” ({})", f.0, if f.1 { "an assembly" } else { "a part" })).unwrap_or_default();
            let others: Vec<String> = facts.iter().filter(|f| !f.4).map(|f| format!("{}{}", f.0, if f.1 { " (assembly)" } else { "" })).collect();
            self.chat.workspace = format!("On screen now: {on_screen}. {}", if others.is_empty() { "No other tabs are open.".to_string() } else { format!("Other open tabs: {}.", others.join(", ")) });
        }
        let busy = self.sketch.is_some() || self.editing.is_some();
        self.chat.selection = self.selection_for_assistant();
        // Notes and sessions belong to the project: its folder, or the folder of the part on screen.
        self.chat.project = self.project.clone().or_else(|| self.path.as_ref().and_then(|p| p.parent().map(PathBuf::from)));
        let was_reviewing = self.chat.reviewing();
        let doc_at_start = self.doc_id;
        let mut agents = self.chat.pump(&mut self.engine, busy);
        if self.chat.open {
            egui::Panel::right("assistant").exact_size(crate::chat::WIDTH).resizable(false).frame(egui::Frame::new().fill(theme::panel())).show(ui, |ui| {
                let drawn = self.chat.ui(ui, &mut self.engine, busy);
                agents.changed |= drawn.changed;
                agents.select = drawn.select.or(agents.select.take());
                agents.open = drawn.open;
                agents.keep_all = drawn.keep_all;
            });
        }
        if agents.keep_all {
            // Keep what is waiting in every other tab, each in its own part.
            for doc in self.tabs.iter_mut().flatten() {
                if let Some(review) = doc.review.take() {
                    review.keep(&mut doc.engine);
                    doc.review_base = None;
                }
            }
            self.review_base = None;
            self.refresh_mesh();
        }
        self.chat.other_reviews = self.tabs.iter().flatten().filter(|d| d.review.is_some()).count();
        self.chat.other_changes = self.tabs.iter().flatten().filter_map(|d| d.review.as_ref()).map(|r| r.changes()).sum();
        // What an agent asked of the app itself: a new tab, a save.
        self.agent_acting = true;
        for (ask, reply) in std::mem::take(&mut self.chat.asks) {
            let clean = |name: &str| name.trim().trim_end_matches(".json").trim_end_matches(".sprocky").chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '-' }).collect::<String>();
            let folder = self.chat.project.clone().filter(|f| !f.as_os_str().is_empty());
            let result = match (ask, folder) {
                (crate::chat::Ask::Tabs(args), folder) => {
                    let done = if let Some(name) = args["open"].as_str() {
                        self.open_by_name(name)
                    } else if let Some(name) = args["close"].as_str() {
                        let facts = self.tab_facts();
                        match facts.iter().position(|f| f.0.eq_ignore_ascii_case(name.trim())) {
                            None => Err(format!("No tab is called “{}”.", name.trim())),
                            Some(i) if facts[i].2 || facts[i].3 => Err(format!("“{}” has {} and was left open. Save it first, or leave it for the person.", facts[i].0, if facts[i].3 { "changes waiting for the person's review" } else { "unsaved changes" })),
                            Some(i) => {
                                self.close_tab(i);
                                Ok(format!("Closed “{}”.", facts[i].0))
                            }
                        }
                    } else if !args["rename"].is_null() {
                        match (args["rename"]["from"].as_str(), args["rename"]["to"].as_str()) {
                            (Some(from), Some(to)) => self.rename_file(from, to),
                            _ => Err("`rename` needs {\"from\": the name it has, \"to\": the new name, or folder/name to move it}.".into()),
                        }
                    } else {
                        Ok(String::new())
                    };
                    let facts = self.tab_facts();
                    let open: Vec<serde_json::Value> = facts.iter().map(|f| serde_json::json!({"name": f.0, "kind": if f.1 { "assembly" } else { "part" }, "unsaved_changes": f.2, "changes_waiting_for_review": f.3, "on_screen": f.4})).collect();
                    let closed: Vec<String> = folder
                        .iter()
                        .flat_map(|f| crate::project::files(f).into_iter().map(move |file| (crate::project::name_of(f, &file), file)))
                        .filter(|(name, _)| !facts.iter().any(|f| name.rsplit('/').next().is_some_and(|last| last.eq_ignore_ascii_case(&f.0))))
                        .map(|(name, file)| format!("{name}{}", if file.to_string_lossy().ends_with(".assembly.json") { " (assembly)" } else if file.to_string_lossy().ends_with(".drawing.json") { " (drawing)" } else { "" }))
                        .collect();
                    let state = serde_json::json!({"open_tabs": open, "in_the_project_but_not_open": closed});
                    match done {
                        Ok(said) => sprocky_ai::ToolResult::ok(format!("{said}\n{state}")),
                        Err(why) => sprocky_ai::ToolResult::failed(format!("{why}\n{state}")),
                    }
                }
                (crate::chat::Ask::NewProject(name), _) => {
                    let name = clean(&name);
                    let folder = Self::projects_home().join(&name);
                    if name.is_empty() {
                        sprocky_ai::ToolResult::failed("Give the project a name.")
                    } else if folder.exists() && std::fs::read_dir(&folder).is_ok_and(|mut d| d.next().is_some()) {
                        // An existing project of that name: carry on in it rather than making a second.
                        self.project = Some(folder.clone());
                        self.project_listed = f64::NEG_INFINITY;
                        sprocky_ai::ToolResult::ok(format!("A project called “{name}” already exists at {}; it is now the open project. Its parts are listed in the left panel; use `inspect_part` to study them.", folder.display()))
                    } else {
                        match std::fs::create_dir_all(&folder) {
                            Ok(()) => {
                                self.project = Some(folder.clone());
                                self.project_listed = f64::NEG_INFINITY;
                                if let Some(doc) = self.assembly.as_mut().filter(|d| d.folder.as_os_str().is_empty()) {
                                    doc.folder = folder.clone();
                                }
                                sprocky_ai::ToolResult::ok(format!("Created the project “{name}” at {}. Parts and assemblies you save now go there.", folder.display()))
                            }
                            Err(e) => sprocky_ai::ToolResult::failed(format!("The folder could not be created: {e}")),
                        }
                    }
                }
                (crate::chat::Ask::LookAtAssembly(args), _) => {
                    let view = serde_json::from_value::<[f64; 3]>(args["view"].clone()).ok();
                    match self.assembly.as_mut().and_then(|doc| Some((doc.picture(view)?, doc.colours()))) {
                        Some((png, colours)) => sprocky_ai::ToolResult { ok: true, text: format!("A picture of the assembly. {colours}."), pictures: vec![sprocky_ai::tools::Picture::png(&png)] },
                        None => sprocky_ai::ToolResult::failed("There is nothing in the assembly to draw yet."),
                    }
                }
                (crate::chat::Ask::LookAtDrawing, _) => match self.drawing.as_mut() {
                    Some(doc) => sprocky_ai::ToolResult { ok: true, text: "The sheet as it stands.".into(), pictures: vec![sprocky_ai::tools::Picture::png(&doc.picture(1600))] },
                    None => sprocky_ai::ToolResult::failed("No drawing is on screen."),
                },
                (crate::chat::Ask::Drawing(args), folder) => {
                    // Which drawing: the one named, else the one on screen. A new one when the name is new, or nothing is open.
                    let named = args["drawing"].as_str().map(clean).filter(|n| !n.is_empty());
                    let on_screen = self.drawing.is_some().then(|| tab_title(&self.path));
                    let reading = args.as_object().is_none_or(|o| o.keys().all(|k| k == "drawing"));
                    let elsewhere = named.is_some() && named.as_deref().map(str::to_lowercase) != on_screen.as_deref().map(str::to_lowercase);
                    let mut trouble = None;
                    if elsewhere || self.drawing.is_none() {
                        let file = named.as_ref().zip(folder.as_ref()).map(|(n, f)| f.join(format!("{n}.drawing.json")));
                        let tab = file.as_ref().and_then(|f| self.tabs.iter().position(|t| t.as_ref().is_some_and(|t| t.path.as_ref() == Some(f))));
                        if let Some(index) = tab {
                            self.switch_tab(index);
                        } else if let Some(file) = file.clone().filter(|f| f.exists()) {
                            self.open_path(file);
                        } else if reading {
                            trouble = Some(match &named {
                                Some(name) => format!("There is no drawing called “{name}”. Give `standard_views_of` or `views` to start it."),
                                None => "No drawing is open. Call `drawing` with `standard_views_of` to start one.".to_string(),
                            });
                        } else {
                            // A new one in a tab of its own, named after what it shows when no name was given.
                            let name = named.clone().or_else(|| args["standard_views_of"].as_str().map(clean)).or_else(|| args["views"][0]["of"].as_str().map(clean)).filter(|n| !n.is_empty()).unwrap_or_else(|| "Drawing".to_string());
                            let from = self.active_tab();
                            self.tabs[from] = Some(self.park());
                            self.tabs.push(None);
                            let folder = folder.clone().unwrap_or_default();
                            self.path = (!folder.as_os_str().is_empty()).then(|| folder.join(format!("{name}.drawing.json")));
                            let mut doc = crate::drawing_ui::DrawingDoc::new(folder);
                            doc.drawing.title.title = name;
                            self.drawing = Some(doc);
                            self.ribbon = Ribbon::Drawing;
                            self.refresh_mesh();
                        }
                    }
                    self.chat.in_assembly = self.assembly.is_some();
                    self.chat.in_drawing = self.drawing.is_some();
                    match (trouble, self.drawing.as_mut()) {
                        (Some(why), _) => sprocky_ai::ToolResult::failed(why),
                        (None, None) => sprocky_ai::ToolResult::failed("That drawing could not be opened."),
                        (None, Some(doc)) => match doc.agent(&args) {
                            Err(why) => sprocky_ai::ToolResult::failed(why),
                            Ok(state) => {
                                let picture = (!reading).then(|| sprocky_ai::tools::Picture::png(&doc.picture(1600)));
                                let mut saved = String::new();
                                if !reading {
                                    self.modified = true;
                                    if let Some(path) = self.path.clone().filter(|p| p.is_absolute()) {
                                        match doc.save(&path) {
                                            Ok(()) => {
                                                self.modified = false;
                                                self.project_listed = f64::NEG_INFINITY;
                                            }
                                            Err(why) => saved = format!(" It could not be saved: {why}"),
                                        }
                                    }
                                }
                                sprocky_ai::ToolResult { ok: true, text: format!("{state}{saved}"), pictures: picture.into_iter().collect() }
                            }
                        },
                    }
                }
                (crate::chat::Ask::Assemble(args), folder) => {
                    // Looking at it (apart, or at a point of its motion) changes nothing in the file.
                    let reading = args.as_object().is_none_or(|o| o.keys().all(|k| ["explode", "move_to", "sweep", "assembly"].contains(&k.as_str())));
                    let viewing = reading && args.as_object().is_some_and(|o| !o.is_empty());
                    if self.assembly.is_none() && reading {
                        sprocky_ai::ToolResult::failed("No assembly is open. Call `assemble` with `add_parts` to start one.")
                    } else if self.assembly.is_none() && folder.is_none() {
                        sprocky_ai::ToolResult::failed("There is no project folder yet, so there are no saved parts to assemble. Create one with `new_project`, save the parts there with `save_part`, then try again.")
                    } else {
                        // Which assembly: the one named, else the one on screen, else the project's only one. A new one only when none fits.
                        let named = args["assembly"].as_str().map(clean).filter(|n| !n.is_empty());
                        let on_screen = self.assembly.is_some().then(|| tab_title(&self.path));
                        let mut trouble = None;
                        let mut start = None;
                        if named.is_some() && named.as_deref().map(str::to_lowercase) != on_screen.as_deref().map(str::to_lowercase) || self.assembly.is_none() {
                            let existing: Vec<String> = {
                                let mut all: Vec<String> = self.tab_facts().into_iter().filter(|f| f.1).map(|f| f.0).collect();
                                for file in folder.iter().flat_map(|f| std::fs::read_dir(f).into_iter().flatten().flatten()).filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.ends_with(".assembly.json")) {
                                    let name = tab_title(&Some(PathBuf::from(file)));
                                    if !all.iter().any(|a| a.eq_ignore_ascii_case(&name)) {
                                        all.push(name);
                                    }
                                }
                                all
                            };
                            match (&named, existing.as_slice()) {
                                (Some(name), _) if existing.iter().any(|e| e.eq_ignore_ascii_case(name)) => trouble = self.open_by_name(name).err(),
                                (Some(name), _) => start = Some(Some(name.clone())),
                                (None, [only]) => trouble = self.open_by_name(&only.clone()).err(),
                                (None, []) => start = Some(None),
                                (None, several) => trouble = Some(format!("The project has several assemblies: {}. Say which with `assembly`.", several.join(", "))),
                            }
                        }
                        if let Some(name) = start {
                            // Start one in a new tab; whatever was on screen keeps its review.
                            let from = self.active_tab();
                            self.tabs[from] = Some(self.park());
                            self.tabs.push(None);
                            let folder = folder.clone().unwrap_or_default();
                            self.project.get_or_insert(folder.clone());
                            self.path = name.map(|n| folder.join(format!("{n}.assembly.json")));
                            self.assembly = Some(crate::assembly_ui::AssemblyDoc::new(folder));
                        }
                        self.chat.in_assembly = self.assembly.is_some();
        self.chat.in_drawing = self.drawing.is_some();
                        if let Some(why) = trouble.or_else(|| self.assembly.is_none().then(|| "That assembly could not be opened.".to_string())) {
                            let _ = reply.send(sprocky_ai::ToolResult::failed(why));
                            continue;
                        }
                        let doc = self.assembly.as_mut().expect("checked");
                        let outcome = doc.agent(&args);
                        let saved = match (&outcome, args["save_as"].as_str().map(clean).filter(|n| !n.is_empty())) {
                            (Ok(_), Some(name)) => {
                                let path = doc.folder.join(format!("{name}.assembly.json"));
                                Some(if path.is_absolute() { doc.save(&path).map(|()| path) } else { Err("there is no project folder to save into; call `new_project` first".to_string()) })
                            }
                            _ => None,
                        };
                        if !reading {
                            self.modified = true;
                            self.refresh_mesh();
                            self.fit(Some(iso_rotation()));
                        } else if viewing {
                            self.refresh_mesh();
                        }
                        match (outcome, saved) {
                            (Err(why), _) => sprocky_ai::ToolResult::failed(why),
                            (Ok(_), Some(Err(why))) => sprocky_ai::ToolResult::failed(format!("The assembly was made but could not be saved: {why}")),
                            (Ok(state), saved) => {
                                if let Some(Ok(path)) = saved {
                                    self.path = Some(path);
                                    self.modified = false;
                                    self.project_listed = f64::NEG_INFINITY;
                                } else if let (false, Some(path), Some(doc)) = (reading, self.path.clone().filter(|p| p.is_absolute()), &self.assembly) {
                                    // An assembly that has a file is saved after each change the agent makes: it has no review step to wait for.
                                    if doc.save(&path).is_ok() {
                                        self.modified = false;
                                        self.project_listed = f64::NEG_INFINITY;
                                    }
                                }
                                sprocky_ai::ToolResult::ok(state.to_string())
                            }
                        }
                    }
                }
                (crate::chat::Ask::SavePart(None), _) if self.path.is_some() && self.assembly.is_none() => {
                    let path = self.path.clone().expect("checked");
                    self.save_for_agent(path)
                }
                (_, None) => sprocky_ai::ToolResult::failed("There is no project folder yet. Create one with `new_project` (ask the person for a name if they have not given one), then try again."),
                (crate::chat::Ask::SavePart(name), Some(folder)) => match name.map(|n| clean(&n)).filter(|n| !n.is_empty()) {
                    Some(name) if self.assembly.is_none() => self.save_for_agent(folder.join(format!("{name}.sprocky.json"))),
                    _ => sprocky_ai::ToolResult::failed("Give a name to save this part under."),
                },
                (crate::chat::Ask::NewPart(name), Some(folder)) => {
                    let name = clean(&name);
                    let path = folder.join(format!("{name}.sprocky.json"));
                    if name.is_empty() || path.exists() || self.path.as_ref() == Some(&path) || self.tabs.iter().flatten().any(|d| d.path.as_ref() == Some(&path)) {
                        sprocky_ai::ToolResult::failed(format!("There is already a part called “{name}” in this project. To change it, bring it on screen with `tabs` (open) and use `apply`; use another name only for a different part."))
                    } else {
                        // The agent's own request: the tab it was working in keeps its review and steps aside.
                        let from = self.active_tab();
                        self.tabs[from] = Some(self.park());
                        self.tabs.push(None);
                        self.path = Some(path);
                        self.project.get_or_insert(folder);
                        self.refresh_mesh();
                        agents.changed = false;
                        sprocky_ai::ToolResult::ok(format!("A new, empty part “{name}” is open in its own tab. Build it with `apply`, then `save_part`."))
                    }
                }
            };
            let _ = reply.send(result);
        }
        self.agent_acting = false;
        for file in std::mem::take(&mut agents.open) {
            self.open_path(file);
        }
        // A review begins: remember the body as it was, to show what changed against it. It ends: forget it.
        // (Only for the document that was on screen all along: one that an agent just opened starts clean.)
        let was_reviewing = was_reviewing && self.doc_id == doc_at_start;
        if self.doc_id == doc_at_start && (self.chat.reviewing() != was_reviewing || self.chat.show_changes != self.show_changes) {
            // (A review that came back with its tab already has its "before".)
            self.review_base = if !self.chat.reviewing() { None } else if was_reviewing || self.review_base.is_some() { self.review_base.take() } else { self.last_mesh.clone() };
            self.show_changes = self.chat.show_changes;
            agents.changed = true;
        }
        if agents.changed {
            self.modified |= self.chat.reviewing() || was_reviewing;
            if !self.engine.features().iter().any(|f| Some(&f.id) == self.selected.as_ref()) {
                self.selected = None;
            }
            self.refresh_mesh();
        }
        if let Some(id) = agents.select.filter(|id| !busy && self.engine.features().iter().any(|f| f.id == *id)) {
            self.selected = Some(id);
        }
        if self.sketch.is_some() || self.editing.is_some() {
            egui::Panel::right("inspector").exact_size(theme::INSPECTOR).resizable(false).frame(egui::Frame::new().fill(theme::panel()).inner_margin(12)).show(ui, |ui| {
                if self.sketch.is_some() {
                    self.sketch_inspector(ui);
                } else {
                    self.feature_inspector(ui);
                }
            });
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| self.views(ui));

        self.toasts(&ctx);
        self.palette(&ctx);
        for action in std::mem::take(&mut self.pending) {
            self.run(action);
        }

        // Screenshot mode: let the layout settle, save one frame, then quit.
        if let Some(path) = self.shot.clone() {
            self.camera.finish_animation();
            self.scene_dirty = true;
            ctx.request_repaint();
            // Normally the eighth frame; with SPROCKY_SHOT_DELAY, the first frame after that many seconds.
            let due = match std::env::var("SPROCKY_SHOT_DELAY").ok().and_then(|s| s.parse::<f64>().ok()) {
                Some(delay) => !self.shot_taken && self.now >= delay,
                None => self.frames == 8,
            };
            if due {
                self.shot_taken = true;
                eprintln!("keyboard focus: {}", if ctx.memory(|m| m.focused()).is_some() { "in a field" } else { "none" });
                if let Some(s) = &self.sketch {
                    eprintln!("part to snap to: {}", s.part_summary());
                }
                // Close the window once the picture is saved, so the graphics stack shuts down in order.
                let window = ctx.clone();
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |image| {
                    crate::write_png(&path, &image);
                    window.send_viewport_cmd(egui::ViewportCommand::Close);
                })));
            }
        }
    }
}

/// A small cube drawn the way each display style shows a part, for the style buttons.
fn display_icon(painter: &egui::Painter, center: Pos2, style: Display, color: Color32) {
    let r = 8.0;
    let corner = |k: usize| center + egui::Vec2::angled(std::f32::consts::TAU * (k as f32 / 6.0 - 0.25)) * r;
    // Corners run clockwise from the top; the nearest corner of the cube sits at the centre.
    let (top, upper_right, lower_right, bottom, lower_left, upper_left) = (corner(0), corner(1), corner(2), corner(3), corner(4), corner(5));
    let line = Stroke::new(1.3, color);
    if matches!(style, Display::ShadedEdges | Display::Shaded) {
        for (face, strength) in [([top, upper_right, center, upper_left], 0.22), ([upper_left, center, bottom, lower_left], 0.45), ([center, upper_right, lower_right, bottom], 0.7)] {
            painter.add(egui::Shape::convex_polygon(face.to_vec(), color.gamma_multiply(strength), Stroke::NONE));
        }
    }
    if style != Display::Shaded {
        painter.add(egui::Shape::closed_line(vec![top, upper_right, lower_right, bottom, lower_left, upper_left], line));
        for end in [upper_left, upper_right, bottom] {
            painter.line_segment([center, end], line);
        }
    }
    if style == Display::Wireframe {
        for end in [top, lower_left, lower_right] {
            painter.extend(egui::Shape::dashed_line(&[center, end], Stroke::new(1.0, color.gamma_multiply(0.75)), 2.0, 1.8));
        }
    }
}
