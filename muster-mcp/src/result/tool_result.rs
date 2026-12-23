use rmcp::{ErrorData, model::CallToolResult};
use serde::Serialize;
use serde_json::Value;

use super::tool_failure::ToolFailure;

/// What a tool answers: its result, or why it has none.
pub type ToolResult = Result<CallToolResult, ToolFailure>;

/// `value` serialized, which a tool's views always are.
///
/// # Errors
/// Returns an internal error if the value cannot be serialized.
pub(crate) fn json<T: Serialize>(value: &T) -> Result<Value, ToolFailure> {
    serde_json::to_value(value)
        .map_err(|error| ErrorData::internal_error(error.to_string(), None).into())
}

/// A structured result of `view`.
///
/// # Errors
/// Returns an internal error if the view cannot be serialized.
pub(crate) fn structured<View: Serialize>(view: &View) -> ToolResult {
    Ok(CallToolResult::structured(json(view)?))
}
