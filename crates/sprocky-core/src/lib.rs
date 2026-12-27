//! sprocky-core: the document model, the command layer and the rebuild engine.
//!
//! Everything that changes a model is a [`Command`]. The GUI, the CLI and AI
//! agents all go through [`Engine::apply`], so there is exactly one path to
//! test and one path to optimize. This crate has no kernel and no UI
//! dependency: geometry is delegated to a [`Kernel`] implementation.

pub mod assembly;
pub mod command;
pub mod crash;
pub mod drawing;
pub mod engine;
pub mod error;
pub mod kernel;
pub mod model;
pub mod sketch;

pub use command::{Command, ExportFormat, Response, State};
pub use engine::Engine;
pub use error::SprockyError;
pub use kernel::{BodyProps, BoolOp, Frame, Kernel, RenderMesh};
pub use sketch::{SketchGeometry, SolveReport};
pub use model::*;
