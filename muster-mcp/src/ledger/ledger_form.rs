use std::str::FromStr;

use muster_domain::{
    coordination::{
        AgentId, LEDGER_DETAIL_MAX_BYTES, LedgerDetail, LedgerDetailError, LedgerKind, TodoId,
    },
    text::{ListForm, ValueList},
};
use strum::Display;

use crate::{
    coordination::todo_id_in, process::definition::process_fields::invalid,
    result::tool_error::ToolError, runtime::arg_field::ArgField,
};

/// The words a refused ledger argument is told in: the form it must take,
/// and what was found instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display)]
pub(crate) enum LedgerForm {
    /// What a blank detail is found as.
    #[strum(serialize = "a blank entry")]
    Blank,
    /// The form a detail is written in, before its most bytes.
    #[strum(serialize = "a non-blank entry of at most")]
    Detail,
    /// The unit a detail's size is counted in.
    #[strum(serialize = "bytes")]
    Bytes,
    /// The form a kind is written in, before its choices.
    #[strum(serialize = "one of")]
    Kind,
    /// The form an agent's name is written in.
    #[strum(serialize = "an agent's name, as message_agents lists it")]
    Agent,
}

impl LedgerForm {
    /// `count` bytes, as a detail's size is told.
    pub(crate) fn bytes(count: usize) -> String {
        format!("{count} {}", Self::Bytes)
    }

    /// The form a detail must take, naming its most bytes.
    pub(crate) fn detail_form() -> String {
        format!("{} {}", Self::Detail, Self::bytes(LEDGER_DETAIL_MAX_BYTES))
    }

    /// The form a kind must take, naming every kind.
    pub(crate) fn kind_form() -> String {
        format!(
            "{} {}",
            Self::Kind,
            ValueList::of::<LedgerKind>().written(ListForm::Commas)
        )
    }

    /// The kind an agent typed as `kind`.
    ///
    /// # Errors
    /// Returns the caller's mistake for a kind no entry has.
    pub(crate) fn parse_kind(kind: &str) -> Result<LedgerKind, ToolError> {
        LedgerKind::from_str(kind.trim())
            .map_err(|_| invalid(ArgField::Kind, &Self::kind_form(), kind))
    }

    /// The detail an agent typed as `detail`.
    ///
    /// # Errors
    /// Returns the caller's mistake, naming `field`, for a blank detail or one past
    /// [`LEDGER_DETAIL_MAX_BYTES`].
    pub(crate) fn parse_detail(field: ArgField, detail: &str) -> Result<LedgerDetail, ToolError> {
        LedgerDetail::try_new(detail).map_err(|error| {
            let found = match error {
                LedgerDetailError::Blank => Self::Blank.to_string(),
                LedgerDetailError::TooLong => Self::bytes(detail.trim().len()),
            };
            invalid(field, &Self::detail_form(), &found)
        })
    }

    /// The agent an agent typed as `name`, exactly as typed.
    ///
    /// # Errors
    /// Returns the caller's mistake for a name no agent could have.
    pub(crate) fn parse_agent(name: &str) -> Result<AgentId, ToolError> {
        AgentId::exactly(name)
            .ok_or_else(|| invalid(ArgField::Agent, &Self::Agent.to_string(), name))
    }

    /// The thread an agent typed as `todo`, when it typed one.
    ///
    /// # Errors
    /// Returns the caller's mistake for a blank or overlong id.
    pub(crate) fn parse_thread(todo: Option<&str>) -> Result<Option<TodoId>, ToolError> {
        todo.map(|id| todo_id_in(ArgField::Todo, id)).transpose()
    }
}
