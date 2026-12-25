//! The command layer. One JSON object per command, one JSON object back.

use crate::error::SprockyError;
use crate::kernel::BodyProps;
use crate::model::{Feature, Vec3};
use crate::sketch::SolveReport;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    /// Append a feature. Rejected, with nothing changed, if the model would not rebuild.
    Add { feature: Feature },
    /// Replace the feature that has the same id.
    Update { feature: Feature },
    Delete { id: String },
    Suppress { id: String, suppressed: bool },
    Undo,
    Redo,
    /// Report the current state without changing anything.
    State,
    /// Remove every feature.
    Clear,
    Open { path: String },
    Save { path: String },
    Export {
        format: ExportFormat,
        path: String,
        /// STL only: largest gap between mesh and true surface, in mm. Default 0.01.
        #[serde(default)]
        tolerance: Option<f64>,
    },
    /// Write a PNG picture of the body.
    Snapshot {
        path: String,
        #[serde(default)]
        view: Option<Vec3>,
        #[serde(default)]
        size: Option<[usize; 2]>,
    },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    Stl,
    Step,
}

/// How much work the last rebuild did. `reused` features came from the cache.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct RebuildStats {
    pub recomputed: usize,
    pub reused: usize,
    pub micros: u64,
    /// Features whose edges or faces had moved and were found again.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub reattached: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// The compact summary returned after every command. It is deliberately small:
/// an agent pays for every token, so the feature list is only sent on request.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct State {
    pub feature_count: usize,
    /// `null` until a feature creates material.
    pub body: Option<BodyProps>,
    pub rebuild: RebuildStats,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Response {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<SprockyError>,
    /// The state after the command. On an error this is the unchanged state.
    #[serde(flatten)]
    pub state: State,
    /// For a sketch with geometry that was just added or updated: how well it is constrained.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sketch: Option<SolveReport>,
    /// Full feature definitions. Only present in the answer to `state` and `open`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub features: Option<Vec<Feature>>,
}
