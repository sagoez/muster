use std::{
    path::Path,
    process::{Child, Command, Stdio},
};

use muster_domain::value::Pid;

/// A program that runs until it is killed.
const SLEEPER: &str = "sleep";
/// How long it would run, in seconds, should a test never stop it.
const SLEEP_SECONDS: &str = "30";

/// A child of the test process that runs until stopped, killed and reaped
/// on drop at the latest.
pub struct Sleeper(Child);

impl Sleeper {
    /// A sleeper started in the test's own folder.
    pub fn start() -> Self {
        Self::spawn(&mut Self::command())
    }

    /// A sleeper started in `dir`.
    pub fn start_in(dir: &Path) -> Self {
        Self::spawn(Self::command().current_dir(dir))
    }

    /// The command line a shell runs to start a sleeper.
    pub fn shell_line() -> String {
        format!("{SLEEPER} {SLEEP_SECONDS}")
    }

    /// Its pid.
    pub fn pid(&self) -> Pid {
        Pid::try_new(self.0.id()).unwrap()
    }

    /// Kills it and reaps it, so its pid no longer runs.
    pub fn stop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }

    /// The command starting a sleeper with nothing on its stdin or stdout.
    fn command() -> Command {
        let mut command = Command::new(SLEEPER);
        command
            .arg(SLEEP_SECONDS)
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        command
    }

    /// The sleeper `command` starts.
    fn spawn(command: &mut Command) -> Self {
        Self(command.spawn().unwrap())
    }
}

impl Drop for Sleeper {
    /// Stops it, so no test leaves a process behind.
    fn drop(&mut self) {
        self.stop();
    }
}
