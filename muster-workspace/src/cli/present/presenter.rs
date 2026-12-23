//! How every command presents itself to a person: framed with cliclack's
//! intro, logs, spinners, prompts and outro at an interactive terminal, or
//! as plain lines otherwise. The choice is made once per command, by
//! [`Presenter::detect`], and every cliclack call lives here.

use std::{
    error::Error,
    io::{self, Write},
};

use cliclack::{
    ProgressBar, Theme, confirm, intro, log, multiselect, outro, outro_cancel, select, set_theme,
    spinner,
};
use console::{Term, style};
use muster_domain::value::{ProcessName, ProjectName, printable};
use muster_protocol::service::ProcessStatus;

use crate::{
    cli::{
        failure::error::CliError,
        present::{
            interrupt_guard::InterruptGuard, presenter_theme::MusterTheme, spinners::Spinners,
            surroundings::Surroundings,
        },
        rows::{
            columns::Columns,
            health::Health,
            problem::Problem,
            report::{Report, SUMMARY_SEPARATOR},
            row::{NOTE_INDENT, Row},
            row_kind::RowKind,
        },
        status::LineFit,
    },
    detect::Candidate,
};

/// The question that picks a process.
const CHOOSE_PROCESS: &str = "Which process?";
/// What the plain fallback says it could not ask, choosing a process.
const CHOOSE_PROCESS_ASKED: &str = "which process";
/// The argument that answers it up front.
const CHOOSE_PROCESS_ARGUMENT: &str = "its name, as `muster ps` lists it";
/// The question that picks what `muster init` adds.
const CHOOSE_CANDIDATES: &str = "Which processes should muster run?";
/// What the plain fallback says it could not ask, choosing candidates.
const CHOOSE_CANDIDATES_ASKED: &str = "which processes to add";
/// The argument that answers it up front.
const CHOOSE_CANDIDATES_ARGUMENT: &str = "--yes to add the suggested ones";
/// How a failed frame closes when the report carries no summary.
const FAILED_OUTRO: &str = "failed";
/// Columns before a frame's note: the guide bar and the gap after it.
const FRAME_NOTE_INDENT: usize = 3;

/// How a command presents itself: framed and asking questions at an
/// interactive terminal, plain lines that never ask anywhere else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presenter {
    /// cliclack frames, spinners and prompts on the terminal.
    Interactive,
    /// One marked line per fact, warnings and problems on stderr and the
    /// rest on stdout, no prompts and no spinners.
    Plain,
}

impl Presenter {
    /// The presentation of a command asked for JSON when `json` is set, from
    /// what it finds around it; the interactive one installs muster's theme.
    pub fn detect(json: bool) -> Self {
        let presenter = Self::for_surroundings(Surroundings::current(json));
        if presenter.is_interactive() {
            set_theme(MusterTheme);
        }
        presenter
    }

    /// The presentation `surroundings` call for.
    pub fn for_surroundings(surroundings: Surroundings) -> Self {
        if surroundings.interactive() {
            Self::Interactive
        } else {
            Self::Plain
        }
    }

    /// Whether it frames, spins and asks.
    pub fn is_interactive(self) -> bool {
        self == Self::Interactive
    }

    /// Opens a frame titled `title`, made [`printable`] whatever built it.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of a failed write.
    pub fn open(self, title: impl AsRef<str>) -> io::Result<()> {
        match self {
            Self::Interactive => intro(style(printable(title.as_ref())).bold()),
            Self::Plain => Ok(()),
        }
    }

    /// Prints `report` whole: opened by its title, its rows, then closed.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of a failed write.
    pub fn show(self, report: &Report) -> io::Result<()> {
        self.open(report.title())?;
        self.finish(report)
    }

    /// Prints `report`'s rows into the frame already open, then closes it.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of a failed write.
    pub fn finish(self, report: &Report) -> io::Result<()> {
        self.body(report)?;
        self.close(report)
    }

    /// Prints `report`'s rows and what to run next: one framed line each, or
    /// the plain lines, warnings and problems on stderr.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of a failed write.
    pub fn body(self, report: &Report) -> io::Result<()> {
        match self {
            Self::Interactive => {
                let columns = Columns::of(report.rows());
                report
                    .rows()
                    .iter()
                    .try_for_each(|row| Self::framed_row(row, columns))?;
                match report.next_step() {
                    Some(step) => log::info(step),
                    None => Ok(()),
                }
            },
            Self::Plain => report.write_split(&mut anstream::stdout(), &mut anstream::stderr()),
        }
    }

    /// Closes the frame with `report`'s summary, as a failure when it failed.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of a failed write.
    pub fn close(self, report: &Report) -> io::Result<()> {
        match (self, report.failed()) {
            (Self::Interactive, true) => {
                outro_cancel(report.summary().as_deref().unwrap_or(FAILED_OUTRO))
            },
            (Self::Interactive, false) => outro(report.summary().as_deref().unwrap_or_default()),
            (Self::Plain, _) => Ok(()),
        }
    }

    /// Closes an open frame under `error` as a `■` line with its hint
    /// dimmed beneath, or prints it so on stderr.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of a failed write.
    pub fn fail(self, error: &dyn Error) -> io::Result<()> {
        match self {
            Self::Interactive => {
                Term::stderr().show_cursor()?;
                let problem = Problem::of(error);
                let text = problem
                    .hints()
                    .iter()
                    .fold(problem.head().clone(), |text, hint| {
                        format!("{text}\n{}", RowKind::frame_dimmed(hint))
                    });
                log::error(text)?;
                outro_cancel("")
            },
            Self::Plain => {
                Problem::of(error).print();
                Ok(())
            },
        }
    }

    /// How wide a failure reason under a row may be: in a frame, the
    /// terminal's width behind the guide; otherwise the width of stderr,
    /// where a failed row goes, behind the note's indent.
    pub fn reason_fit(self) -> LineFit {
        match self {
            Self::Interactive => LineFit::on_terminal(&Term::stderr(), FRAME_NOTE_INDENT),
            Self::Plain => LineFit::on_terminal(&Term::stderr(), NOTE_INDENT.len()),
        }
    }

    /// Says `line` as a step inside the open frame, or as a plain line.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of a failed write.
    pub fn step(self, line: &str) -> io::Result<()> {
        let line = printable(line);
        match self {
            Self::Interactive => log::step(line),
            Self::Plain => Self::print_line(&line),
        }
    }

    /// Closes the open frame with `line`, or prints it as a plain line.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of a failed write.
    pub fn conclude(self, line: &str) -> io::Result<()> {
        let line = printable(line);
        match self {
            Self::Interactive => outro(line),
            Self::Plain => Self::print_line(&line),
        }
    }

    /// The spinner a command shows while it waits for its processes; it draws
    /// nothing in the plain layout.
    pub fn spinners(self) -> Spinners {
        Spinners::new(self.is_interactive())
    }

    /// Checks that a process can be chosen by asking, before anything else
    /// is done to ask it.
    ///
    /// # Errors
    /// Returns [`CliError::CannotAsk`] naming the argument to pass, in the
    /// plain layout.
    pub fn can_choose_process(self) -> Result<(), CliError> {
        match self {
            Self::Interactive => Ok(()),
            Self::Plain => Err(CliError::CannotAsk {
                question: CHOOSE_PROCESS_ASKED,
                argument: CHOOSE_PROCESS_ARGUMENT,
            }),
        }
    }

    /// Asks which of `candidates`, processes of `project`, the command is
    /// for, showing each one's state.
    ///
    /// # Errors
    /// Returns [`CliError::CannotAsk`] in the plain layout,
    /// [`CliError::NothingToChoose`] when there is no candidate, or
    /// [`CliError::Cancelled`] when the person cancels.
    pub fn choose_process(
        self,
        candidates: &[&ProcessStatus],
        project: &ProjectName,
    ) -> Result<ProcessName, CliError> {
        self.can_choose_process()?;
        if candidates.is_empty() {
            return Err(CliError::NothingToChoose(project.clone()));
        }
        let items: Vec<(ProcessName, String, String)> = candidates
            .iter()
            .map(|process| {
                (
                    process.name().clone(),
                    printable(process.name().as_ref()),
                    Health::of_lifecycle(process).to_string(),
                )
            })
            .collect();
        Self::asked(|| select(CHOOSE_PROCESS).items(&items).interact())
    }

    /// Asks which of `candidates` `muster init` adds, the suggested ones
    /// chosen to begin with, showing each one's command and source.
    ///
    /// # Errors
    /// Returns [`CliError::CannotAsk`] in the plain layout, or
    /// [`CliError::Cancelled`] when the person cancels.
    pub fn choose_candidates(self, candidates: &[Candidate]) -> Result<Vec<Candidate>, CliError> {
        self.can_confirm(CHOOSE_CANDIDATES_ASKED, CHOOSE_CANDIDATES_ARGUMENT)?;
        let items: Vec<(Candidate, String, String)> = candidates
            .iter()
            .map(|candidate| {
                (
                    candidate.clone(),
                    printable(candidate.name().as_ref()),
                    printable(&format!(
                        "{}{SUMMARY_SEPARATOR}{}",
                        candidate.command(),
                        candidate.source()
                    )),
                )
            })
            .collect();
        let suggested: Vec<Candidate> = candidates
            .iter()
            .filter(|candidate| candidate.suggested())
            .cloned()
            .collect();
        Self::asked(|| {
            multiselect(CHOOSE_CANDIDATES)
                .items(&items)
                .initial_values(suggested)
                .required(false)
                .interact()
        })
    }

    /// Asks `question`, which `argument` answers up front, offering
    /// `initial`, and answers whether the person agreed.
    ///
    /// # Errors
    /// Returns [`CliError::CannotAsk`] naming `asked` and `argument` in the
    /// plain layout, or [`CliError::Cancelled`] when the person cancels.
    pub fn confirm(
        self,
        question: &str,
        initial: bool,
        asked_for: &'static str,
        argument: &'static str,
    ) -> Result<bool, CliError> {
        self.can_confirm(asked_for, argument)?;
        Self::asked(|| confirm(question).initial_value(initial).interact())
    }

    /// Checks that a yes-or-no question about `asked_for`, which `argument`
    /// answers up front, can be asked, before anything else is done.
    ///
    /// # Errors
    /// Returns [`CliError::CannotAsk`] in the plain layout.
    pub fn can_confirm(
        self,
        asked_for: &'static str,
        argument: &'static str,
    ) -> Result<(), CliError> {
        match self {
            Self::Interactive => Ok(()),
            Self::Plain => Err(CliError::CannotAsk {
                question: asked_for,
                argument,
            }),
        }
    }

    /// The answer to the question `ask` asks, with Ctrl-C held as a flag while
    /// it is on screen, so one pressed before the prompt reads keys raw cancels
    /// it rather than killing the command mid-frame. One already pressed under
    /// an enclosing guard cancels before the question is put.
    ///
    /// # Errors
    /// Returns [`CliError::Cancelled`] when the person cancelled, or a
    /// [`CliError::Terminal`] when the terminal failed.
    pub(super) fn asked<T>(ask: impl FnOnce() -> io::Result<T>) -> Result<T, CliError> {
        let guard = InterruptGuard::arm();
        if guard.interrupted() {
            return Err(CliError::Cancelled);
        }
        let answer = ask().map_err(Self::prompt_failure);
        if guard.interrupted() {
            return Err(CliError::Cancelled);
        }
        answer
    }

    /// A spinner line drawn on the terminal, showing `message`.
    pub(super) fn start_spinner(message: String) -> ProgressBar {
        let line = spinner();
        line.start(message);
        line
    }

    /// The failure of a prompt: cancelled when the person pressed Esc or
    /// Ctrl-C, a terminal failure otherwise.
    fn prompt_failure(error: io::Error) -> CliError {
        match error.kind() {
            io::ErrorKind::Interrupted => CliError::Cancelled,
            _ => CliError::Terminal(error),
        }
    }

    /// Writes `text` and a line break to stdout.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of a failed write.
    fn print_line(text: &str) -> io::Result<()> {
        let mut stdout = anstream::stdout();
        stdout.write_all(format!("{text}\n").as_bytes())?;
        stdout.flush()
    }

    /// `row` as a framed line of its kind, its label padded to `width` and its
    /// notes dimmed under it.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of a failed write.
    fn framed_row(row: &Row, columns: Columns) -> io::Result<()> {
        let text = Self::framed_text(row, columns);
        match row.kind() {
            RowKind::Ok => log::success(text),
            RowKind::Hint => log::warning(text),
            RowKind::Fail => log::error(text),
            RowKind::Idle => {
                let mark = row.kind().frame_mark();
                Term::stderr().write_str(&MusterTheme.format_log(&text, &mark))
            },
            RowKind::Plain => log::info(text),
            RowKind::Dim => log::remark(style(text).dim()),
        }
    }

    /// The text of `row` in a frame: its label padded to `width`, then its
    /// detail, then each note dimmed on a line of its own.
    fn framed_text(row: &Row, columns: Columns) -> String {
        let mut text = row.labeled_text(columns);
        for note in row.notes() {
            text.push('\n');
            text.push_str(&RowKind::frame_dimmed(note));
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use muster_client::FailureKind;

    use super::*;
    use crate::cli::command_line::cli_exit::CliExit;

    /// Labels pad to the widest one so the details line up.
    #[test]
    fn framed_labels_line_up() {
        console::set_colors_enabled(false);
        let rows = [
            Row::labeled(RowKind::Ok, "api", "running"),
            Row::labeled(RowKind::Fail, "dev server", "failed").with_note("boom"),
            Row::unlabeled(RowKind::Dim, "/p/muster.yml"),
        ];
        let columns = Columns::of(&rows);

        assert_eq!(
            Presenter::framed_text(&rows[0], columns),
            "api         running"
        );
        assert_eq!(
            anstream::adapter::strip_str(&Presenter::framed_text(&rows[1], columns)).to_string(),
            "dev server  failed\nboom"
        );
        assert_eq!(Presenter::framed_text(&rows[2], columns), "/p/muster.yml");
    }

    /// The plain layout never asks: each question fails naming the argument
    /// that answers it, as invalid input.
    #[test]
    fn the_plain_layout_never_asks() {
        let error = Presenter::Plain
            .confirm(
                "Remove the project?",
                false,
                "whether to remove the project",
                "--yes",
            )
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "cannot ask whether to remove the project without an interactive terminal; pass --yes"
        );
        assert_eq!(error.kind(), FailureKind::InvalidInput);
        assert!(matches!(
            Presenter::Plain.can_choose_process(),
            Err(CliError::CannotAsk {
                argument: CHOOSE_PROCESS_ARGUMENT,
                ..
            })
        ));
        assert!(matches!(
            Presenter::Plain.choose_process(&[], &shop()),
            Err(CliError::CannotAsk { .. })
        ));
        assert!(matches!(
            Presenter::Plain.choose_candidates(&[]),
            Err(CliError::CannotAsk {
                argument: CHOOSE_CANDIDATES_ARGUMENT,
                ..
            })
        ));
        assert!(Presenter::Interactive.can_choose_process().is_ok());
    }

    /// The project every fixture belongs to.
    fn shop() -> ProjectName {
        ProjectName::try_new("shop").unwrap()
    }

    /// With nothing to choose from, the question is never put.
    #[test]
    fn nothing_to_choose_is_said_before_asking() {
        assert!(matches!(
            Presenter::Interactive.choose_process(&[], &shop()),
            Err(CliError::NothingToChoose(_))
        ));
    }

    /// A prompt cancelled with Esc or Ctrl-C is a cancellation, which exits
    /// as a usage error; anything else is the terminal failing.
    #[test]
    fn a_cancelled_prompt_is_a_usage_cancellation() {
        let cancelled = Presenter::prompt_failure(io::ErrorKind::Interrupted.into());
        assert!(matches!(cancelled, CliError::Cancelled));
        assert_eq!(CliExit::from(cancelled.kind()), CliExit::Usage);
        assert!(matches!(
            Presenter::prompt_failure(io::ErrorKind::BrokenPipe.into()),
            CliError::Terminal(_)
        ));
    }
}
