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
    present::{
        emit::{emit_bytes, fail_command, finish_result, print_result, written},
        presenter::Presenter,
    },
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
            Err(error) => fail_command(json, &error),
        };
        if dry_run {
            let view = match stack.dry_run(store.as_ref(), self.invocation.service(), &planned) {
                Ok(view) => view,
                Err(error) => fail_command(json, &error),
            };
            print_result(json, &view, |view| {
                written(presenter.show(&Report::from(view)))
            });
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
                finish_result(json, view.failed(), &view, |view| {
                    written(presenter.show(&Report::from(view)))
                });
            },
            Err(error) => fail_command(json, &error),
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
        self.with_root(json, CommandName::Coordination, |store, root| {
            CoordinationState::builder()
                .store(store)
                .project(root)
                .build()
                .run(command)
        });
    }

    /// `path` read against the current directory, or the command fails, as JSON
    /// with `json`.
    fn in_cwd_or_fail(&self, path: &Path, json: bool) -> PathBuf {
        self.invocation
            .in_cwd(path)
            .unwrap_or_else(|error| fail_command(json, &error))
    }

    /// Prints what `muster export` came to: the file's text on stdout, escaped
    /// only at a terminal, or where it was written.
    pub(super) fn print_export(json: bool, exported: Result<Exported, CliError>) {
        match exported {
            Ok(Exported::Text(text)) if io::stdout().is_terminal() => {
                emit_bytes(printable_lines(&text).as_bytes());
            },
            Ok(Exported::Text(text)) => emit_bytes(text.as_bytes()),
            Ok(Exported::Written(view)) => {
                let presenter = Presenter::detect(json);
                print_result(json, &view, |view| {
                    written(presenter.show(&Report::from(view)))
                });
            },
            Err(error) => fail_command(json, &error),
        }
    }
}
