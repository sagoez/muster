//! The commands that edit a project's stack.

use muster_client::Action;
use muster_domain::{
    port::LocalState,
    value::{ProcessName, ProcessRef, ProjectRoot},
};

use super::{dispatcher::Dispatcher, ending::YES_FLAG};
use crate::{
    cli::{
        command_line::CommandName,
        failure::error::CliError,
        present::{
            emit::{fail_command, fail_framed, finish_result, print_result, written},
            presenter::Presenter,
        },
        project::registration::registered_row,
        rows::report::Report,
        stack::{
            add::{add, add_rows},
            add_args::AddArgs,
            init::{
                AUTOSTART_ASKED, AUTOSTART_QUESTION, HERE_HINT, InitView, NOTHING_ADDED,
                add_chosen, added_outro, added_rows, candidate_rows, found_in, nothing_found,
                offered, offers_here, scanned, suggested,
            },
            rm::{removable, remove as remove_processes, rm_rows},
            set::{set, set_rows},
            set_args::SetArgs,
        },
        status::output,
    },
    detect::Candidate,
};

/// What `muster init` offers to add, and where.
struct Offer<'a> {
    /// Where the project's stack is kept.
    store: &'a dyn LocalState,
    /// The folder looked in.
    root: &'a ProjectRoot,
    /// What its files offer.
    candidates: &'a [Candidate],
    /// Whether the folder was taken for being the current one.
    here: bool,
}

/// What was chosen of an [`Offer`] and added.
struct Chosen {
    /// The processes added.
    added: Vec<ProcessName>,
    /// Whether each starts with the project.
    autostart: bool,
}

impl Dispatcher<'_> {
    /// `muster set`: the change, then whether a running process waits for its
    /// next start to take it.
    pub(super) fn change(&self, args: SetArgs) {
        let json = args.json();
        let presenter = Presenter::detect(json);
        match set(self.invocation, args) {
            Ok(view) => print_result(json, &view, |view| written(presenter.show(&set_rows(view)))),
            Err(error) => fail_command(json, &error),
        }
    }

    /// `muster rm`: every name is checked before anything is removed, then the
    /// removals are stored and the ones that ran waited for.
    pub(super) fn rm(&self, names: &[ProcessRef], json: bool) {
        let presenter = Presenter::detect(json);
        let prepared = self.invocation.store().and_then(|store| {
            let project = self.invocation.editing_project(store.as_ref())?;
            let resolved = removable(store.as_ref(), &project, names)?;
            Ok((store, project, resolved))
        });
        let (store, project, resolved) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => fail_command(json, &error),
        };
        written(presenter.open(&output::action_title(Action::Remove, project.name())));
        let mut spinners = presenter.spinners();
        let result = self.invocation.connect().and_then(|client| {
            remove_processes(
                &client,
                &self.invocation.editor(store.as_ref()),
                &project,
                &resolved,
                &mut spinners,
            )
        });
        drop(spinners);
        match result {
            Ok(view) => {
                finish_result(json, view.failed(), &view, |view| {
                    written(presenter.finish(&rm_rows(view)))
                });
            },
            Err(error) => fail_framed(presenter, json, &error),
        }
    }

    /// `muster init`: what the folder's files offer, chosen at a terminal,
    /// listed elsewhere, or the suggested ones added with `--yes`.
    pub(super) fn init(&self, yes: bool, json: bool) {
        let presenter = Presenter::detect(json);
        let prepared = self.invocation.store().and_then(|store| {
            let target = self.invocation.registering_target(store.as_ref())?;
            let candidates = offered(store.as_ref(), target.root())?;
            let here = !self.invocation.names_project()
                && offers_here(&self.invocation.cwd()?, target.root());
            Ok((store, target, candidates, here))
        });
        let (store, target, candidates, offered_here) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => fail_command(json, &error),
        };
        let root = target.root();
        if json || yes || !presenter.is_interactive() || candidates.is_empty() {
            let (added, registered) = if yes {
                match add_chosen(
                    store.as_ref(),
                    &self.invocation.editor(store.as_ref()),
                    root,
                    &suggested(&candidates),
                    None,
                ) {
                    Ok(added) => added,
                    Err(error) => fail_command(json, &error),
                }
            } else {
                (Vec::new(), None)
            };
            let view = InitView::builder()
                .folder(root.as_ref().clone())
                .candidates(candidates)
                .added(added)
                .registered(registered)
                .offered_here(offered_here)
                .build();
            print_result(json, &view, |view| {
                let report = match (view.candidates().is_empty(), yes) {
                    (true, _) => nothing_found(view),
                    (false, true) => added_rows(view),
                    (false, false) => candidate_rows(view),
                };
                written(presenter.show(&report));
            });
            return;
        }
        written(presenter.open(&CommandName::Init.invocation()));
        match self.choose_and_add(presenter, &Offer {
            store: store.as_ref(),
            root,
            candidates: &candidates,
            here: offered_here,
        }) {
            Ok(None) => written(presenter.conclude(NOTHING_ADDED)),
            Ok(Some(chosen)) => {
                written(presenter.conclude(&added_outro(&chosen.added, chosen.autostart)));
            },
            Err(error) => fail_framed(presenter, false, &error),
        }
    }

    /// Asks at the terminal, through `presenter`, which processes of `offer` to
    /// add and whether they start with the project, then adds them; none when
    /// nothing was chosen.
    ///
    /// # Errors
    /// Returns the [`CliError`] of a terminal that cannot ask, or a store that
    /// cannot be read or written.
    fn choose_and_add(
        &self,
        presenter: Presenter,
        offer: &Offer<'_>,
    ) -> Result<Option<Chosen>, CliError> {
        presenter
            .step(&scanned(offer.root.as_ref()))
            .map_err(CliError::Terminal)?;
        if offer.here {
            presenter.step(HERE_HINT).map_err(CliError::Terminal)?;
        }
        presenter
            .step(&found_in(offer.candidates))
            .map_err(CliError::Terminal)?;
        let chosen = presenter.choose_candidates(offer.candidates)?;
        if chosen.is_empty() {
            return Ok(None);
        }
        let autostart = presenter.confirm(
            AUTOSTART_QUESTION,
            *offer.store.load()?.default_autostart(),
            AUTOSTART_ASKED,
            YES_FLAG,
        )?;
        let (added, registered) = add_chosen(
            offer.store,
            &self.invocation.editor(offer.store),
            offer.root,
            &chosen,
            Some(autostart),
        )?;
        if let Some(project) = &registered {
            presenter
                .body(&Report::new(CommandName::Init.invocation(), vec![
                    registered_row(project),
                ]))
                .map_err(CliError::Terminal)?;
        }
        Ok(Some(Chosen { added, autostart }))
    }

    /// `muster add`: the process stored, registering its folder when it is no
    /// project yet.
    pub(super) fn add_process(&self, args: AddArgs) {
        let json = args.json();
        let presenter = Presenter::detect(json);
        match add(self.invocation, args) {
            Ok(view) => print_result(json, &view, |view| written(presenter.show(&add_rows(view)))),
            Err(error) => fail_command(json, &error),
        }
    }
}
