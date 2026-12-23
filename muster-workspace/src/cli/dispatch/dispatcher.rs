use crate::cli::command_line::invocation::Invocation;

/// Runs each command of one [`Invocation`] and prints what it came to. Its
/// methods sit with the concern they serve, one file each.
pub struct Dispatcher<'a> {
    /// The project named and the ports the command runs on.
    pub(super) invocation: &'a Invocation<'a>,
}
