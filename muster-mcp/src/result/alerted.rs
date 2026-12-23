use getset::Getters;
use rmcp::model::{CallToolResult, ContentBlock};
use serde::Serialize;
use typed_builder::TypedBuilder;

use super::{
    standing::Standing,
    tool_result::{ToolResult, json},
};
use crate::stack::events::alerts_view::AlertsView;

/// Opens each alert line appended to a rendered result's text.
const ALERT_LINE_PREFIX: &str = "[alert]";

/// A result `view` carrying, beside its own fields, the alerts the call
/// heard.
#[derive(Debug, Clone, PartialEq, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct Alerted<View> {
    /// The result itself.
    #[serde(flatten)]
    view: View,
    /// The alerts this connection had not heard yet.
    #[serde(flatten)]
    alerts: AlertsView,
}

impl<View> Alerted<View> {
    /// `view` with `alerts` beside it.
    pub fn of(view: View, alerts: &AlertsView) -> Self {
        Self::builder().view(view).alerts(alerts.clone()).build()
    }
}

impl<View: Serialize> Alerted<View> {
    /// A structured result of this view and its alerts, as `standing` flags
    /// it.
    ///
    /// # Errors
    /// Returns an internal error if the view cannot be serialized.
    pub(crate) fn flagged(&self, standing: Standing) -> ToolResult {
        let value = json(self)?;
        Ok(match standing {
            Standing::Failed => CallToolResult::structured_error(value),
            Standing::Answered => CallToolResult::structured(value),
        })
    }

    /// A result whose content is the compact `text` muster wrote, followed by
    /// one line per alert, and whose structured content is this view with
    /// the alerts beside it.
    ///
    /// # Errors
    /// Returns an internal error if the view cannot be serialized.
    pub(crate) fn rendered(&self, text: String, standing: Standing) -> ToolResult {
        let mut result = self.flagged(standing)?;
        let mut text = text;
        for alert in self.alerts.alerts() {
            text.push_str(&format!(
                "\n{ALERT_LINE_PREFIX} {} {} {}",
                alert.process().as_deref().unwrap_or_default(),
                alert.kind(),
                alert.detail()
            ));
        }
        result.content = vec![ContentBlock::text(text)];
        Ok(result)
    }
}
