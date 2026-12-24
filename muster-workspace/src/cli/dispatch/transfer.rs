//! `muster export`, `import` and `coordination`: state read from a file, or written
//! to one.

use std::{
    io::{self, IsTerminal},
    path::{Path, PathBuf},
};

use muster_domain::config::ImportMode;
use muster_os::sanitize::printable_lines;

use super::dispatcher::Dispatcher;
use crate::cli::{
    command_line::CommandName,
    failure::error::CliError,
    present::{answer_form::AnswerForm, or_end::OrEnd, output::Output, presenter::Presenter},
    rows::report::Report,
    transfer::{
        coordination::CoordinationState,
        coordination_command::CoordinationCommand,
        export::Exported,
        import::{ImportEdit, StackRead},
    },
};

impl Dispatcher<'_> {
    /// `muster import`: the whole file checked, the plan shown or applied in
    /// one transaction, and removed processes that ran waited for.
    pub(super) fn import(&self, file: Option<&str>, mode: ImportMode, dry_run: bool, json: bool) {
        let presenter = Presenter::detect(json);
        let prepared = self.invocation.store().and_then(|store| {
            let stack = StackRead::of(self.invocation, store.as_ref(), file)?;
            let planned = stack.plan(store.as_ref(), mode)?;
            Ok((store, stack, planned))
        });
        let (store, stack, planned) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => AnswerForm::of(json).fail(&error),
        };
        if dry_run {
            let view = match stack.dry_run(store.as_ref(), self.invocation.service(), &planned) {
                Ok(view) => view,
                Err(error) => AnswerForm::of(json).fail(&error),
            };
            AnswerForm::of(json).print(&view, |view| presenter.show(&Report::from(view)).or_end());
            return;
        }
        let mut spinners = presenter.spinners();
        let editor = self.invocation.editor(store.as_ref());
        let result = if planned.removed().is_empty() {
            Ok(None)
        } else {
            self.invocation.connect().map(Some)
        }
        .and_then(|client| {
            ImportEdit::builder()
                .store(store.as_ref())
                .editor(&editor)
                .read(&stack)
                .mode(mode)
                .client(client.as_ref())
                .build()
                .apply(&mut spinners)
        });
        drop(spinners);
        match result {
            Ok(view) => {
                AnswerForm::of(json).finish(view.failed(), &view, |view| {
                    presenter.show(&Report::from(view)).or_end()
                });
            },
            Err(error) => AnswerForm::of(json).fail(&error),
        }
    }

    /// `muster coordination`: export or restore the project's shared state.
    pub(super) fn coordinate(&self, command: CoordinationCommand, json: bool) {
        let command = match command {
            CoordinationCommand::Export { file } => CoordinationCommand::Export {
                file: self.in_cwd_or_fail(&file, json),
            },
            CoordinationCommand::Import { file } => CoordinationCommand::Import {
                file: self.in_cwd_or_fail(&file, json),
            },
        };
        let result = self.invocation.store().and_then(|store| {
            let project = self.invocation.project(store.as_ref())?;
            let waker = self.invocation.ports().mail_waker(store.clone());
            CoordinationState::builder()
                .store(store.as_ref())
                .project(project.root())
                .mailbox(store.as_ref())
                .flags(self.invocation.ports().mail_flags().as_ref())
                .waker(waker.as_ref())
                .build()
                .run(command)
        });
        Self::print_answer(json, CommandName::Coordination, result);
    }

    /// `path` read against the current directory, or the command fails, as JSON
    /// with `json`.
    fn in_cwd_or_fail(&self, path: &Path, json: bool) -> PathBuf {
        self.invocation
            .in_cwd(path)
            .unwrap_or_else(|error| AnswerForm::of(json).fail(&error))
    }

    /// Prints what `muster export` came to: the file's text on stdout, escaped
    /// only at a terminal, or where it was written.
    pub(super) fn print_export(json: bool, exported: Result<Exported, CliError>) {
        match exported {
            Ok(Exported::Text(text)) if io::stdout().is_terminal() => {
                Output::Raw(printable_lines(&text).as_bytes()).emit();
            },
            Ok(Exported::Text(text)) => Output::Raw(text.as_bytes()).emit(),
            Ok(Exported::Written(view)) => {
                let presenter = Presenter::detect(json);
                AnswerForm::of(json)
                    .print(&view, |view| presenter.show(&Report::from(view)).or_end());
            },
            Err(error) => AnswerForm::of(json).fail(&error),
        }
    }
}
