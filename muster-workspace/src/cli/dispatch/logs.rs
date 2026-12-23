//! `muster logs`: a log, a screen, or the lines a filter asks for.

use std::{
    cell::Cell,
    io::{self, IsTerminal, Write},
};

use anstream::{AutoStream, ColorChoice};
use muster_client::{LogRead, ProjectIdentityView};
use muster_domain::value::ProcessRef;
use muster_os::sanitize::printable_lines;
use muster_protocol::service::ProjectStatus;
use muster_terminal::coloring::Coloring;

use super::dispatcher::Dispatcher;
use crate::cli::{
    command_line::CommandName,
    control::process_choice::ProcessChoice,
    failure::error::CliError,
    logs::{
        followed_output::FollowedOutput, log_filter_args::LogFilterArgs, log_follow::LogFollow,
        omitted_lines::OmittedLines, project_log_slice::ProjectLogSlice, rendered_log::RenderedLog,
        terminal_safe::TerminalSafe, unrendered_lines::UnrenderedLines,
    },
    present::{answer_form::AnswerForm, or_end::OrEnd, output::Output, presenter::Presenter},
    status::Title,
};

/// Ends a log printed on a terminal that did not end its last line.
const LINE_BREAK: &[u8] = b"\n";

impl Dispatcher<'_> {
    /// Prints a process's log or screen, or follows its log until interrupted;
    /// the process is chosen at a terminal when `name` names none. A log is
    /// printed as the lines a log reader shows, with nothing that moves the
    /// cursor or changes the terminal, colored only on a terminal that draws
    /// color. A screen printed to anything but a terminal is written byte for
    /// byte; on a terminal only its text, layout and colors are.
    pub(super) fn logs(&self, name: Option<ProcessRef>, follow: bool, screen: bool, json: bool) {
        let asking = name.is_none();
        let presenter = Self::asking_first(
            Presenter::detect(json),
            json,
            asking,
            Presenter::can_choose_process,
        );
        let project = self.project_or_fail(json);
        if asking {
            presenter
                .open(Title::of_command(CommandName::Logs, project.name()))
                .or_end();
        }
        let frame_open = Cell::new(asking);
        let pick = |status: &ProjectStatus| {
            let chosen = ProcessChoice::builder()
                .project(&project)
                .name(name.as_ref())
                .presenter(presenter)
                .build()
                .among(status)?;
            if frame_open.replace(false) {
                presenter.conclude(chosen.as_ref()).or_end();
            }
            Ok::<_, CliError>(chosen)
        };
        let on_terminal = !json && io::stdout().is_terminal();
        let coloring = Self::log_coloring(json);
        let result = self.invocation.connect().and_then(|client| {
            if follow {
                let mut out = io::stdout().lock();
                match LogFollow::builder()
                    .project(&project)
                    .json(json)
                    .coloring(coloring)
                    .build()
                    .run(&client, pick, &mut out)? {}
            }
            client.for_project(&project).logs(pick, screen)
        });
        let framing = if frame_open.get() {
            presenter
        } else {
            Presenter::Plain
        };
        match result {
            Ok(read) if json => {
                let text = read.text_in(&project);
                AnswerForm::of(json).print(&text, |_| {});
                UnrenderedLines::builder()
                    .process(read.name())
                    .count(text.unrendered_lines().unwrap_or_default())
                    .build()
                    .warn();
            },
            Ok(read) if read.log().is_some() => match Self::print_log(&read, coloring) {
                Ok(dropped) => {
                    UnrenderedLines::builder()
                        .process(read.name())
                        .count(dropped)
                        .build()
                        .warn();
                },
                Err(error) => Err(error).or_end(),
            },
            Ok(read) if on_terminal => Self::print_safely(read.bytes()).or_end(),
            Ok(read) => Output::Raw(read.bytes()).emit(),
            Err(error) => AnswerForm::of(json).fail_in(framing, &error),
        }
    }

    /// How `muster logs` colors a log: as anstream colors every other command's
    /// output, so `NO_COLOR`, `CLICOLOR`, `CLICOLOR_FORCE`, `TERM` and whether
    /// stdout is a terminal count the same; JSON is never colored.
    fn log_coloring(json: bool) -> Coloring {
        if json || AutoStream::choice(&io::stdout()) == ColorChoice::Never {
            Coloring::Plain
        } else {
            Coloring::Colored
        }
    }

    /// Prints the log `read` holds as the lines a log reader shows, colored as
    /// `coloring` asks, a piece at a time rather than built whole first, and
    /// returns how many lines rendering dropped.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of a failed write.
    fn print_log(read: &LogRead, coloring: Coloring) -> io::Result<usize> {
        let mut stdout = io::stdout().lock();
        let mut out = RenderedLog::new(&mut stdout, coloring);
        out.write_all(read.bytes())?;
        out.finish()?;
        let dropped = out.take_faults();
        stdout.flush()?;
        Ok(dropped)
    }

    /// Prints `bytes` on this terminal through [`TerminalSafe`], ending on a
    /// line break.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of a failed write.
    fn print_safely(bytes: &[u8]) -> io::Result<()> {
        let mut out = TerminalSafe::new(anstream::stdout());
        out.write_all(bytes)?;
        if !bytes.is_empty() && !bytes.ends_with(LINE_BREAK) {
            out.write_all(LINE_BREAK)?;
        }
        out.flush()
    }

    /// Prints the lines of a process's log that `filter` asks for, escapes
    /// removed, through the log reader agents use; the process is chosen at a
    /// terminal when `name` names none.
    pub(super) fn filtered_logs(
        &self,
        name: Option<ProcessRef>,
        filter: &LogFilterArgs,
        json: bool,
    ) {
        let presenter = Self::asking_first(
            Presenter::detect(json),
            json,
            name.is_none(),
            Presenter::can_choose_process,
        );
        let query = filter
            .query()
            .unwrap_or_else(|error| AnswerForm::of(json).fail(&error));
        let project = self.project_or_fail(json);
        let choice = ProcessChoice::builder()
            .project(&project)
            .name(name.as_ref())
            .presenter(presenter)
            .build();
        let result = self.invocation.connect().and_then(|client| {
            client
                .for_project(&project)
                .log_slice(|status| choice.among(status), &query)
        });
        match result {
            Ok(view) => {
                let report = ProjectLogSlice::builder()
                    .project(ProjectIdentityView::from(&project))
                    .slice(view)
                    .build();
                AnswerForm::of(json).print(&report, |report| {
                    let view = report.slice();
                    if view.omitted_lines() > 0 {
                        Output::Line(&OmittedLines(view.omitted_lines()).to_string()).emit();
                    }
                    if !view.text().is_empty() {
                        Output::Line(&printable_lines(view.text())).emit();
                    }
                });
                let view = report.slice();
                UnrenderedLines::builder()
                    .process(view.process())
                    .count(view.unrendered_lines())
                    .build()
                    .warn();
            },
            Err(error) => AnswerForm::of(json).fail(&error),
        }
    }
}
