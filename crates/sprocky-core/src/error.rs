use serde::{Deserialize, Serialize};

/// A structured error. `code` is stable and machine-readable; `hint` tells an
/// agent (or a person) what to try next.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SprockyError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl SprockyError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.into(), message: message.into(), feature: None, hint: None }
    }
    pub fn feature(mut self, id: &str) -> Self {
        self.feature = Some(id.into());
        self
    }
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

impl std::fmt::Display for SprockyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.code, self.message)
    }
}

impl std::error::Error for SprockyError {}
