//! The boundary between the application and the geometry kernel.
//! The engine only ever talks to this trait, so the kernel can be swapped.

use crate::model::{Segment, Profile, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::io::Write;

/// A sketch plane in 3D: `point = origin + u * x + v * y`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub origin: Vec3,
    pub x: Vec3,
    pub y: Vec3,
    pub normal: Vec3,
}

impl Frame {
    pub fn to_3d(&self, p: Vec2) -> Vec3 {
        [
            self.origin[0] + self.x[0] * p[0] + self.y[0] * p[1],
            self.origin[1] + self.x[1] * p[0] + self.y[1] * p[1],
            self.origin[2] + self.x[2] * p[0] + self.y[2] * p[1],
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BoolOp {
    Union,
    Subtract,
    Intersect,
}

/// Measured facts about the body. Returned after every command so an agent
/// can check its work without rendering anything.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BodyProps {
    pub volume: f64,
    pub area: f64,
    pub center_of_mass: Vec3,
    pub bbox_min: Vec3,
    pub bbox_max: Vec3,
    pub faces: usize,
    pub edges: usize,
}

/// Triangles and edge lines for drawing a body on screen.
#[derive(Clone, Debug, Default)]
pub struct RenderMesh {
    pub positions: Vec<[f32; 3]>,
    /// One unit normal per position, taken from the true surface.
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    /// Which face each triangle belongs to (index into the body's faces).
    pub triangle_faces: Vec<u32>,
    /// Edge lines as point pairs: `[a0, b0, a1, b1, ...]`.
    pub edges: Vec<[f32; 3]>,
    /// Which edge of the body each pair belongs to.
    pub edge_ids: Vec<u32>,
}

pub trait Kernel {
    type Solid: Clone;

    /// Extrude one profile (outer loop minus holes) lying on `frame` by `vector`.
    fn extrude(&self, frame: &Frame, profile: &Profile, vector: Vec3) -> Result<Self::Solid, String>;
    /// Turn one profile lying on `frame` about the axis through `origin` along `direction`, by `angle` radians.
    fn revolve(&self, frame: &Frame, profile: &Profile, origin: Vec3, direction: Vec3, angle: f64) -> Result<Self::Solid, String>;
    /// Hollow the solid, leaving walls of `thickness` and removing the faces that pass through the points in `open`.
    fn shell(&self, solid: &Self::Solid, thickness: f64, open: &[Vec3]) -> Result<Self::Solid, String>;
    fn rotate(&self, solid: &Self::Solid, origin: Vec3, axis: Vec3, angle: f64) -> Self::Solid;
    fn mirror(&self, solid: &Self::Solid, point: Vec3, normal: Vec3) -> Self::Solid;
    fn copy(&self, solid: &Self::Solid) -> Self::Solid;
    /// Move a profile on `frame` along the curve on `path_frame` that starts at `start` and runs through `segments`.
    fn sweep(&self, frame: &Frame, profile: &Profile, path_frame: &Frame, start: Vec2, segments: &[Segment], closed: bool) -> Result<Self::Solid, String>;
    /// Skin through the outer outlines of the profiles, in order.
    fn loft(&self, sections: &[(Frame, Profile)], ruled: bool) -> Result<Self::Solid, String>;
    fn boolean(&self, a: &Self::Solid, b: &Self::Solid, op: BoolOp) -> Result<Self::Solid, String>;
    fn translate(&self, solid: Self::Solid, by: Vec3) -> Self::Solid;
    /// Keep the part of `solid` on the side of the plane through `point` that `keep` points to.
    fn trim(&self, solid: &Self::Solid, point: Vec3, keep: Vec3) -> Result<Self::Solid, String>;
    /// Round (`round`) or bevel the edges passing through the points in `near`.
    /// Fails with a message starting "no edge" when a point is not on any edge.
    fn blend(&self, solid: &Self::Solid, near: &[Vec3], size: f64, round: bool) -> Result<Self::Solid, String>;
    /// Where references into `before` have gone in `after`. Each of `points` was on an
    /// edge (or, with `faces`, a face) of `before`; where nothing of `after` passes
    /// through it any more, give a point on the edge or face that took its place, if
    /// it is clear which that is. Points that still hold, or cannot be placed, come
    /// back unchanged.
    fn reattach(&self, _before: &Self::Solid, _after: &Self::Solid, points: &[Vec3], _faces: bool) -> Vec<Vec3> {
        points.to_vec()
    }
    fn props(&self, solid: &Self::Solid) -> BodyProps;
    /// The same, taking more care over bodies with free-form faces, where the quick way can be a little out.
    fn measure(&self, solid: &Self::Solid) -> BodyProps {
        self.props(solid)
    }
    /// Triangulate for display. `tolerance` is the largest gap to the true surface, in mm.
    fn tessellate(&self, solid: &Self::Solid, tolerance: f64) -> Result<RenderMesh, String>;

    /// `tolerance` is the largest allowed gap between the mesh and the true surface, in mm.
    fn write_stl(&self, solid: &Self::Solid, tolerance: f64, out: &mut dyn Write) -> Result<(), String>;
    fn write_step(&self, solid: &Self::Solid, out: &mut dyn Write) -> Result<(), String>;
    /// A quick shaded picture from direction `view`, for visual checks without a GPU.
    fn write_png(&self, solid: &Self::Solid, view: Vec3, size: [usize; 2], out: &mut dyn Write) -> Result<(), String>;
}
