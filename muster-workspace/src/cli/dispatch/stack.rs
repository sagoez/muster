//! The commands that edit a project's stack.

use muster_client::Action;
use muster_domain::{port::LocalState, value::ProcessRef};

use super::{dispatcher::Dispatcher, ending::YES_FLAG};
use crate::cli::{
    command_line::CommandName,
    failure::error::CliError,
    present::{answer_form::AnswerForm, or_end::OrEnd, presenter::Presenter},
    project::registration::Registration,
    rows::report::Report,
    stack::{
        add_args::AddArgs,
        init::{
            AUTOSTART_ASKED, AUTOSTART_QUESTION, HERE_HINT, InitAdded, InitEdit, InitOffer,
            InitView, NOTHING_ADDED,
        },
        removal_plan::RemovalPlan,
        set_args::SetArgs,
    },
    status::Title,
};

impl Dispatcher<'_> {
    /// `muster set`: the change, then whether a running process waits for its
    /// next start to take it.
    pub(super) fn change(&self, args: SetArgs) {
        let json = args.json();
        let presenter = Presenter::detect(json);
        match args.apply_to(self.invocation) {
            Ok(view) => AnswerForm::of(json)
                .print(&view, |view| presenter.show(&Report::from(view)).or_end()),
            Err(error) => AnswerForm::of(json).fail(&error),
        }
    }

    /// `muster rm`: every name is checked before anything is removed, then the
    /// removals are stored and the ones that ran waited for.
    pub(super) fn rm(&self, names: &[ProcessRef], json: bool) {
        let presenter = Presenter::detect(json);
        let prepared = self.invocation.store().and_then(|store| {
            let project = self.invocation.editing_project(store.as_ref())?;
            let plan = RemovalPlan::of(store.as_ref(), &project, names)?;
            Ok((store, plan))
        });
        let (store, plan) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => AnswerForm::of(json).fail(&error),
        };
        presenter
            .open(Title::of_action(Action::Remove, plan.project().name()))
            .or_end();
        let mut spinners = presenter.spinners();
        let result = self.invocation.connect().and_then(|client| {
            plan.carry_out(
                &client,
                &self.invocation.editor(store.as_ref()),
                &mut spinners,
            )
        });
        drop(spinners);
        match result {
            Ok(view) => {
                AnswerForm::of(json).finish(view.failed(), &view, |view| {
                    presenter.finish(&Report::from(view)).or_end()
                });
            },
            Err(error) => AnswerForm::of(json).fail_in(presenter, &error),
        }
    }

    /// `muster init`: what the folder's files offer, chosen at a terminal,
    /// listed elsewhere, or the suggested ones added with `--yes`.
    pub(super) fn init(&self, yes: bool, json: bool) {
        let presenter = Presenter::detect(json);
        let prepared = self.invocation.store().and_then(|store| {
            let target = self.invocation.registering_target(store.as_ref())?;
            let offer = InitOffer::of(store.as_ref(), target.root())?;
            let offer = if self.invocation.names_project() {
                offer
            } else {
                offer.seen_from(&self.invocation.cwd()?)
            };
            Ok((store, offer))
        });
        let (store, offer) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => AnswerForm::of(json).fail(&error),
        };
        if json || yes || !presenter.is_interactive() || offer.candidates().is_empty() {
            let added = if yes {
                InitEdit::builder()
                    .settings(store.as_ref())
                    .editor(&self.invocation.editor(store.as_ref()))
                    .root(offer.root())
                    .autostart(None)
                    .build()
                    .add(&offer.suggested())
                    .unwrap_or_else(|error| AnswerForm::of(json).fail(&error))
            } else {
                InitAdded::default()
            };
            let view = InitView::builder()
                .folder(offer.root().as_ref().clone())
                .candidates(offer.candidates().clone())
                .added(added.added().clone())
                .registered(added.registered().clone())
                .offered_here(offer.offered_here())
                .build();
            AnswerForm::of(json).print(&view, |view| {
                let report = match (view.candidates().is_empty(), yes) {
                    (true, _) => view.nothing_found(),
                    (false, true) => view.additions(),
                    (false, false) => view.offer(),
                };
                presenter.show(&report).or_end();
            });
            return;
        }
        presenter.open(CommandName::Init.invocation()).or_end();
        match self.choose_and_add(presenter, store.as_ref(), &offer) {
            Ok(None) => presenter.conclude(NOTHING_ADDED).or_end(),
            Ok(Some(outro)) => presenter.conclude(&outro).or_end(),
            Err(error) => AnswerForm::Lines.fail_in(presenter, &error),
        }
    }

    /// Asks at the terminal, through `presenter`, which processes of `offer` to
    /// add to the stack in `store` and whether they start with the project,
    /// then adds them. Returns how to end, none when nothing was chosen.
    ///
    /// # Errors
    /// Returns the [`CliError`] of a terminal that cannot ask, or a store that
    /// cannot be read or written.
    fn choose_and_add(
        &self,
        presenter: Presenter,
        store: &dyn LocalState,
        offer: &InitOffer,
    ) -> Result<Option<String>, CliError> {
        presenter
            .step(&InitView::scanned(offer.root().as_ref()))
            .map_err(CliError::Terminal)?;
        if offer.offered_here() {
            presenter.step(HERE_HINT).map_err(CliError::Terminal)?;
        }
        presenter
            .step(&offer.found_in())
            .map_err(CliError::Terminal)?;
        let chosen = presenter.choose_candidates(offer.candidates())?;
        if chosen.is_empty() {
            return Ok(None);
        }
        let autostart = presenter.confirm(
            AUTOSTART_QUESTION,
            *store.load()?.default_autostart(),
            AUTOSTART_ASKED,
            YES_FLAG,
        )?;
        let added = InitEdit::builder()
            .settings(store)
            .editor(&self.invocation.editor(store))
            .root(offer.root())
            .autostart(Some(autostart))
            .build()
            .add(&chosen)?;
        if let Some(project) = added.registered() {
            presenter
                .body(&Report::new(CommandName::Init.invocation(), vec![
                    Registration::Done.row(project),
                ]))
                .map_err(CliError::Terminal)?;
        }
        Ok(Some(added.outro(autostart)))
    }

    /// `muster add`: the process stored, registering its folder when it is no
    /// project yet.
    pub(super) fn add_process(&self, args: AddArgs) {
        let json = args.json();
        let presenter = Presenter::detect(json);
        match args.add_to(self.invocation) {
            Ok(view) => AnswerForm::of(json)
                .print(&view, |view| presenter.show(&Report::from(view)).or_end()),
            Err(error) => AnswerForm::of(json).fail(&error),
        }
    }
}
