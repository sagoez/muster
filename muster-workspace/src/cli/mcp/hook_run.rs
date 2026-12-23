use std::{
    io::{self, Read, Write},
    process::{exit, id as own_pid},
    thread,
    time::Duration,
};

use getset::{CopyGetters, Getters};
use muster_domain::value::Pid;

use crate::cli::command_line::cli_exit::CliExit;

/// How long a plugin hook muster answers may run before its watchdog ends
/// it, printing nothing: past a session start's wait for its server, well
/// inside the agent's own hook limit.
pub const HOOK_DEADLINE: Duration = Duration::from_secs(3);
/// The most bytes of a hook's input read: past any the agent sends but a
/// huge write, which then reads as malformed and is let be.
pub const HOOK_INPUT_MAX_BYTES: u64 = 16 * 1024 * 1024;
/// The key holding an event's own answer, as Claude Code and Codex both
/// read it.
pub const SPECIFIC_OUTPUT: &str = "hookSpecificOutput";
/// The key naming the event answered, inside [`SPECIFIC_OUTPUT`].
pub const EVENT_NAME: &str = "hookEventName";

/// One run of a plugin hook muster answers.
#[derive(Clone, Debug, Getters, CopyGetters)]
pub struct HookRun {
    /// What the agent sent on stdin.
    #[getset(get = "pub")]
    raw: String,
    /// This process, the hook.
    #[getset(get_copy = "pub")]
    hook: Pid,
}

impl HookRun {
    /// Arms the watchdog that ends this hook successfully at
    /// [`HOOK_DEADLINE`], then reads the hook's input from stdin, bounded by
    /// [`HOOK_INPUT_MAX_BYTES`], with this process's pid; none when either
    /// cannot be read.
    pub fn read() -> Option<Self> {
        thread::spawn(|| {
            thread::sleep(HOOK_DEADLINE);
            exit(CliExit::Success.code());
        });
        let mut raw = String::new();
        io::stdin()
            .lock()
            .take(HOOK_INPUT_MAX_BYTES)
            .read_to_string(&mut raw)
            .ok()?;
        Some(Self {
            raw,
            hook: Pid::try_new(own_pid()).ok()?,
        })
    }
}

/// What a plugin hook answers its agent.
#[derive(Clone, Copy, Debug)]
pub struct HookLine<'a>(pub &'a str);

impl HookLine<'_> {
    /// Prints it as the hook's one line of output, in one write, flushed.
    ///
    /// # Errors
    /// Returns the write's error, as when the agent closed the pipe.
    pub fn print(self) -> io::Result<()> {
        let mut out = io::stdout().lock();
        out.write_all(format!("{}\n", self.0).as_bytes())?;
        out.flush()
    }
}
